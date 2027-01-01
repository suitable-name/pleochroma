# 20. Cutting Mode

## What You Will Do

*Cutting mode* is the cutting instructions made for the bench. It takes the design's
steps in the order you cut them and shows *one step per page*, large enough to read
from the lap: the tier, the angle, the indices to cut and what the stone looks like
afterwards. You tick off what you have cut, and the program remembers where you got to,
so you can stop for the day and come back to the same step.

The cutting sheet of Chapter 36 and the Cutting Instructions page of Chapter 3 hold the same
numbers in one long list. Cutting mode is for the moment you are actually cutting and
want one step at a time, the next one always in front of you.

This chapter covers opening cutting mode, reading a step, the keys, the done marks and
index ticks, what happens when the design changes under your marks, where the marks are
kept, and how to start over.

## Opening Cutting Mode

Open a design in the editor and solve it (Chapter 5), then start cutting mode in any of
four ways:

- Click **Cut Mode** in the editor's command bar.
- Choose **Edit > Cutting Mode...** in the menu bar.
- Press **Start Cut Mode** on the Cutting Instructions place. When the list there shows
  a library design, the program opens it in the editor first and asks what to do with
  unsaved changes.
- Press Ctrl+K, type `cutting` and run **Cutting Mode...** (Chapter 19).

Cutting mode covers the whole window. It builds the steps first (a moment on a large
design: "Getting the cutting steps ready...") and then opens on the first step you have
not marked done. A design you have never marked opens on step 1, and a design with
every step done opens on the last step.

All four are dim while there is nothing to cut: no design is open, the design has no
tiers, or it does not solve yet. The button in the command bar and the palette command
say why, and so does **Start Cut Mode** while its list shows the open design; the menu
item is only grayed out. Only **Start Cut Mode**
also works without an open design, when its list shows a library design. The list shows
a library design too while the open design has no steps to list. All four are also dim
while the guided walkthrough (**Help > Guide: New Design Walkthrough**) has the advanced
tools locked.

## Reading a Step

On a desktop window (1100 pixels wide or more) the page has a header, a body in two
columns and a bar of buttons at the bottom. The header holds the design's name, the
**Done** badge of a finished step, the help button and **Close**. Under it runs the
*step strip*: the progress line ("4 of 12 steps done") and one named cell for each
step (windowed to the steps around the current one when a design has more than 20),
green when done, amber when changed since it was marked, gray when still to cut;
the current step is outlined in cyan, and each cell carries a color stripe for the
stage it belongs to (pavilion, girdle or crown). Click a cell to jump to that step.
Under the indices a card says what to cut to, and a line headed **Next** shows the code,
the angle and the indices of the step after this one.

![Cutting Mode on the third step of a design.](../../../../assets/cutting_mode.png)

On the left is the step itself:

- **Step, side and code.** *Step k of N* at the top, then the *side* of the stone the
  step is on (Crown, Pavilion or Girdle) and the tier's code (P1, G1, C2, T), the label
  the cutting sheet gives it.
- **The angle.** Very large figures beside the code, in degrees as the cutting sheet
  gives it: the number you set on the machine. The figures shrink with the window so
  they always fit. A tier with a cheater offset shows the offset separately under
  Cheater.
- **Indices.** One chip for each index the step cuts, in the order the cutting sheet
  lists them. A step with no index list is cut at index 0 and shows that one chip.
  The chips wrap onto as many rows as the width needs.
- **Cut To** gives the tier's own name and then what its facets meet, in the
  words the cutting sheet uses (Chapter 36): "Crown Main: Meet P1, P2". A step whose
  facets reach no corner of the stone cut so far reads only its depth, "Cut to depth
  2.81 mm.": cut it to the depth by measurement, as explained in
  Chapter 36, "Meet Points on the Sheet".
- **Depth** is the depth to cut to, in millimeters. It needs a girdle width; without one
  it is left out.
- **Mast** is the mast reading of the step.
- **Tool** appears for a concave tier (Chapter 16): the tool code, the azimuth, the
  displacement and the details of the cut.
- **Cheater** shows the cheater offset in degrees, in amber so you do not miss it.
- **Your Note** is the note you wrote on the tier, in amber.

On the first step, when the stone's Crystal Axis is set (by the design or by its
material's default), a part headed **Orientation** says how to hold the rough: "Orient the
rough so the crystal axis (c-axis) ...", then the orientation rule check and the Reason of
an override. The picture under it shows the stone **From Above, as the Crown View**
and **From the Side (Table Up)**, with the axis drawn in amber. A mark with the gear's
tooth count shows where index 0 is. The later steps have neither. Chapter 25 explains
the words and the figures.

Cut To stands at the left, Depth and Mast at the right. Tool, Cheater, Your Note and
Orientation follow below them and appear only when the step has them. To see another
step, click its cell in the step strip under the header.

On the right are two pictures that change with the step. The stone fills the free
height; the index wheel stands beside it (below it in a narrower window):

- **The stone after this step.** The rough as it is cut by every step up to and
  including this one, drawn like the Solid view, with this tier's facets highlighted
  and turned the way you last looked at the stone in the editor. The line under it
  says which step it shows.
- **The index wheel.** A ring numbered like the faceting machine's index gear, with
  the indices of this step marked as dots. The line under it names the gear. A
  small tick is drawn for every tooth (on a gear with more than 192 teeth, for every
  few), and the numbers are written at the major divisions only, so a gear with many
  teeth stays readable. In a small wheel the scale numbers thin out. The marked
  indices have their numbers outside the ring; with more than 16 marked they would
  run into each other, so only the dots are drawn. The chips of the step always show
  every index.

At the bottom are **Previous**, the done button (it reads *P3 Done · Next* on step P3,
because it also goes on; a screen reader says "Mark Step Done") and **Next** grouped in the middle,
**Reset Progress** at the right, and the key reminder under them.

In a window narrower than 1100 pixels the blocks are stacked in one column that
scrolls: the step, the stone and the index wheel.

The stone is drawn at the size it is shown, so it stays sharp when the window is big.

## Moving Between Steps

| Button | Key |
| --- | --- |
| **Previous** | Left arrow, Page Up |
| **Next** | Right arrow, Page Down |
| The done button | Space or D (also goes on to the next step) |
| Scroll the page | Up arrow, Down arrow |
| Close | Esc |

Previous and Next only look. They do not mark anything, and you can go back to any
step to read it again. The keys are also listed in Appendix B.

The done button marks the step and goes on to the next one; on a step that is already done it reads
**Mark Not Done** and takes the mark back. Space and D do the same for the
rhythm of cutting: they mark the step done and go on to the next one in one press. On
a step that is already done they just go on, and they never take a mark back. On the
last step they mark it and stay, because there is no step after it; the progress line
then reads "12 of 12 steps done".

A key pressed together with Ctrl, Alt or the Windows key does nothing in cutting mode.
Cutting mode keeps the keyboard while it is open, and the tier table and the other
panels are covered, so Esc is the way out.

## Done Marks and Index Ticks

There are two kinds of mark, and both are kept for the design:

- A *step done* mark means you have cut the whole step. The done button sets it,
  and the same button then reads **Mark Not Done**, which takes the mark back. A
  finished step shows a **Done** badge in the header of the screen.
- An *index tick* means you have cut that one index. Click a chip to tick it; click
  it again to take the tick back. Ticks are for a step with many indices that you cut
  over several sittings: you can see which ones are left.

The two follow each other. All the chips of a step that is done show ticked. Ticking
the last index of a step marks the step done. Taking a tick back from a step that is
done takes the step's done mark away and leaves the other indices ticked, so no work
is lost. Taking the done mark back from a step clears its ticks.

The *step strip* and the progress line count the steps marked done.

## When the Design Changes

A mark belongs to the step as you cut it. If you change the step afterwards, the
mark no longer says anything true, so cutting mode does not trust it. Every mark
stores a *fingerprint* of the step's cutting values: its side, angle, indices,
depth or mast, cheater offset, and for a concave tier its tool values. When the
fingerprint no longer matches:

- The page shows an amber badge, **Changed since you marked it**, and the notice
  explains what to do: cut the step as it reads now, then mark it done again.
- The step does *not* count as done. The progress line adds
  "1 step changed since you marked it" so you can see how many are affected.

Changing the *name*, the *notes* or the *Meets* wording of a tier does not change
its fingerprint, since none of them changes the cut. Changing a tier's angle, its
indices, its depth or its cheater offset does. Moving the tier to another place in the
tier table does not either: the mark follows the tier, not its number.

Cutting mode watches the design while it is open. If you undo or redo, or open another
design, the steps are built again, and the page stays on the same tier if it is still
there. A screen that only says why there are no steps follows the design too: the
steps appear as soon as the design can be cut.

## Starting Again

**Reset Progress**, at the bottom of the screen, removes every mark of the design you are
cutting: all the done marks and all the ticks. It asks first ("Remove every mark for
this design?"); **Reset** goes ahead and **Keep My Marks** cancels. Esc also cancels
the question. After a reset the page goes back to step 1.

Reset Progress touches only the design shown at the top of the screen. Other designs
keep their marks.

## Where Your Marks Are Kept

Marks are kept in *your library on this computer*, filed under the design's
identity. They are *not* written into the design file. That has two effects:

- Saving, copying or sending a design file never carries the marks, so you can pass
  a design to someone else and they start with a clean slate.
- Opening the same design again later, from the library or from its file, finds your
  marks again, as long as it is the same design and this computer's library is the
  one you used.

A mark is written as soon as you make it, so there is nothing to save. Closing the
program in the middle of a design loses nothing.

A design that is open has an id from the moment it opens (Chapter 11), and cutting mode
files its marks under that id. A design that you never save keeps its id only until you
close it, so its marks could not be found again afterwards; save it once to keep them.
If the open design has no id at all, cutting mode does not start and says "This design
has no library identity yet, so its progress could not be kept. Save it once and try
again."

## Limitations

- Cutting mode follows the order of the cutting sheet (pavilion and girdle first,
  then the crown, the table last; Chapter 36). It does not reorder steps, and
  it does not check that you cut them in order.
- The picture of the stone is drawn after a short wait on a large design; the page says
  "The picture of the stone is still being drawn..." until it arrives.
- Marks live on this computer only. On another computer the same design starts with no
  marks.
- A design that does not solve cannot be stepped through; solve it first (Chapter 5).
