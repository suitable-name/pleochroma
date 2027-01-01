# Locating Inclusions from Photos

This tool is alpha. It is not described in the user manual and not part of the website.
It opens with **Locate from Photos...** in the Inclusions row of the Rough Planner, for a
rough that has a mesh.

When you can see an inclusion through the rough but have no 3D model of it, you can
photograph the rough on a fixed camera rig and let the planner work out where it is.
A straight line from the camera to the inclusion is wrong, because light from the
inclusion bends where it leaves the stone. The planner knows the rough's mesh and the
cameras, follows each of your clicks through the surface (the bending is Snell's law)
and into the stone, and finds the point all the clicks agree on. This works on a
*mesh rough* only, because the bending depends on the shape of the surface. In the
**Inclusions** row, **Locate from Photos...** is shown when the rough has a mesh.

## The Rig

The planner assumes cameras that do not move between photos. The default
layout has eight views: +X, -X, +Y and -Y, each seen from both ends, which the program
reads as an upper and a lower camera on each of the four sides ("+X upper", "+X
lower", and so on). The rig's frame has Z pointing up, and every camera looks at the
origin, where the stone stands. **Edit Rigs...** opens the camera rig window, where you
give a rig a name and set, for the whole rig:

- the *stone's refractive index*, which starts at the planner's material (for a
  birefringent stone use the ordinary index, and click the ordinary image in the
  photos), and
- the *surrounding index*: 1 for air, or the liquid's index when the stone is
  photographed in immersion. When it equals the stone's index, light does not bend at
  the surface at all.

and for each view its name, the camera position and look direction in millimeters, the
up direction, the *scale* (the focal length in pixels, or for an orthographic
(telecentric or macro) lens its scale in pixels per millimeter), the principal point
in pixels (the image center unless you know better) and the image size in pixels.
**Fill the 8 Views** writes the default layout from the camera distance, the
elevation, the focal length and the image size; every pose stays editable afterwards,
so a rig that is not symmetric is entered by hand. Rigs are kept in the program's
settings file, so they are there next time. A photo must show the whole picture of its
camera, in the size the view says or as a reduced copy of the same shape. A cropped or
turned photo is refused.

## Calibrating the Rig with a Beam-Splitter Cube

Hand-entered values work without
any calibration. To measure the rig, photograph a beam-splitter cube of known size
instead of the stone, in every view, and use the **Calibrate** tab:

1. Put the cube where the stone will stand, centered on the rig's origin with its faces
   along the rig's axes. Use a backlight or a dark field so that its outer edges show
   as sharp lines (a clear cube against a plain background gives weak outlines). A
   cube looks the same from 24 orientations, so stick a small opaque dot (paint or
   tape) on the corner at +X +Y +Z, and keep it visible.
2. Enter the cube's *datasheet edge length and tolerance* and its glass (N-BK7,
   1.5168, unless the datasheet says otherwise), and how well you know the focal
   lengths (in percent).
3. Load the cube photo of each view. With the **Edge** tool click the two ends of every
   visible outer edge (any two points along the edge will do), and with the **Dot**
   tool click the orientation dot once. The dot is a check: if the corner it names
   lands far from your click, the cube was turned, and the result says so.
4. *Pass 1* fits the camera poses, the focal lengths and the cube's size to the edge
   lines. *Pass 2* is optional and measures how good the whole rig is: the coated
   diagonal of the cube is a known plane inside the glass, and its four edges, seen
   through the faces, are clicked with the **Diag 1** to **Diag 4** tools (several
   clicks along each edge, in at least two views that see it through the glass). The
   program triangulates them through the glass, with the same refraction as for an
   inclusion, and compares them with the true plane. The remaining distance is the
   rig's *measured accuracy*.

The result lists the edge misfit per view in pixels, the *fitted edge against the
datasheet* (so a cube that is outside its tolerance shows: 0.1 mm on a 25.4 mm cube is
0.4 % in scale) and the diagonal check, and **Save Calibrated Rig** stores the refined
poses and focal lengths with the measured accuracy. One caveat belongs next to the
scale line: the image scale is the focal length times the cube's edge divided by the
distance, so *the scale check only means something when the camera distances and the
focal lengths are entered precisely*. With loose values the fit can hide a wrong cube
size in them. Measure the distances, take the focal lengths from a calibration you
trust, set "how well you know the focal lengths" small, and then read the ratio.
Changing a pose later clears the stored calibration, because it described the old
poses.

The cube photos and their marks belong to the open rig. Opening another rig drops
them; the window asks first. **Delete Rig** asks before it deletes a rig, because its
calibration goes with it. Saving under the name of another rig asks before it replaces that one.

## How to Photograph the Rough

The inside of the stone has to be visible. Frosted,
water-worn or sawn surfaces scatter the light and hide it, so polish a small flat
*window* on each face a camera looks through, or put the stone in a clear cell of
*liquid* (immersion) and set the surrounding index to the liquid's. Keep the stone
and the cameras still between the photos, make the photos sharp (PNG or JPEG), and
save them upright: the orientation tag some cameras
write is not applied. Photos are read from where they are when you load them; they are
never copied into the program's files.

Escape closes the window. Its photos and marks stay until the planner is closed.

## Aligning the Mesh to the Rig

The scan's frame is not the rig's, so the planner
fits one rigid move of the mesh for all the views together:

1. Load a photo into each view slot of the locate window (click a row to show its
   photo) and pick the rig.
2. Say which mesh axis points up and which points to the right, and nudge the start
   with turns and shifts if it is off.
3. Choose **Outline** above the photo and click around the stone in each photo, in at
   least two views, and press **Align Mesh to Rig**.

The alignment uses the outlines only, which do not depend on refraction. It reports the
remaining misfit per view in pixels and *refuses to go on above 4 pixels*, with a note.
The outline of the mesh in each photo is its convex outline, so the bays of a non-convex
rough show up as misfit. If the rough is replaced or scaled afterwards (another scan,
or **Fit to Weight**), align again. Adding or removing inclusions does not touch the
alignment.

## Marking

Choose **Point** and click the inclusion in every photo where it is
visible: at least two views, and all eight are better. For a feather or a bundle of silk
choose **Line** (or **Polygon** for a flat inclusion) and click along it, with the same
vertices in the same order in every view. **Undo Click** takes back the last click, and
**Clear** removes what the chosen tool marked in the view; the zoom buttons (1x to 8x)
help with accuracy. The photo shows, and **Solve** uses, the marks of the chosen tool.
Marks of another tool are kept and come back when you choose it again.

## Reading the Result

**Solve** traces every mark through the surface and gives the
inclusion's position in the rough's own coordinates and two separate figures: the
*RMS* (how far the rays pass from the point, which says how well the views agree) and
the *position uncertainty* (how well the geometry of the views pins the point down).
The two can differ: rays that all meet exactly in one point have a zero RMS, yet views
that look at the inclusion from nearly the same direction still leave a nonzero position
uncertainty. The suggested margin is the larger of 0.3 mm and twice the larger of the
RMS and the position uncertainty. Each view has a line with the distance of its ray from the point.
A mark can be unusable, and the line says why: the ray misses the stone, or it hits the
surface beyond the critical angle, so no direct image comes out that way.
A purple line is the crystal axis of the rough. It shows once the axis is known and the
mesh is aligned.

Inside a stone you also see *reflected copies* of an inclusion, from light that bounced
off the back faces. With four or more views the planner checks each view against the
others, and a view that disagrees with them by far more than they disagree among
themselves is flagged: "this view's mark may be a reflected copy". On the photo, a
*hollow green marker* shows where the solved point appears in that view, with its
distance in pixels from your mark; *hollow amber markers* show where its reflected
copies, after one or two bounces, would appear. If your mark is nearer an amber marker
than the green one, you most likely clicked a copy.

## Adding It

The photos give a position, so you set the *radius* of the shell that
stands for the inclusion, in millimeters, to the size of the blob you saw, and the
*margin*, which starts at the suggested one. **Accept** adds the point as a small
closed shell through the same route as a mesh file that you add with
**Add Inclusion...**, so the same checks apply
(an inclusion that reaches the surface is refused) and the addition is one undo step.
A line or polygon can be located but is not yet added as an inclusion: Accept is
disabled with the note that feathers and silk can be located but not yet added. The
marks and the rig of each added inclusion are kept for this session, listed under
"LOCATED THIS SESSION" with **Re-Open**, so you can solve them again after
recalibrating the rig; they are not part of a saved plan (a plan keeps the inclusion's
mesh) and are forgotten when the program closes. After the rig was changed or calibrated
again, align the mesh once more; the outlines are kept.

## What This Is Not

The photos are used for the inclusion's position and size, not
for rendering: the planner does not draw the stone with the inclusion in it. The accuracy
is bounded by the scan's accuracy where the rays enter the stone and by the rig's
calibration, so read the measured accuracy of the rig next to the uncertainty of the
solution. For a birefringent stone only the ordinary ray is traced.
