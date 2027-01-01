# 11. Saving and File Formats

## What You Will Do

This chapter explains the two file formats the editor writes — the
`.psdd` design file (Pleochroma design file), which is this app's own native
format, and the plain `.asc` file — when to use each, and how the app
handles the original file of a design from your library versus a locally edited one. It
also covers opening a file by double-clicking it or giving it on the command
line, the Gem Cut
Studio `.gcs` export, and opening `.gem`/`.gcs` files directly in the editor.

## `.asc` — The Plain Cutting-Instructions File

`.asc` is the long-standing GemCAD format for cutting instructions: a plain
text file listing every facet's angle, index, and meet instruction. Two
places in the program write one, and they write different things:
**Export Edited .asc...** in the File menus writes the open design with your
edits; the disk button in the header of a library design (announced as Export .asc)
writes the file as it was imported.

### Export Edited .asc, from the Editor

While a design is open in the cutting-design editor (Chapter 3), choose
**File > Export Edited .asc...**, in the command bar or at the top of the
window. This re-solves every tier's mast fresh from the
design's current, edited geometry and writes a plain `.asc` file wherever
you choose to save it. If some tier can't currently be solved, the program says
"Cannot export (‹reason›)." — fix that first (Chapter 5). On success, it says
"Exported the edited design to ‹path›."

### Export .asc, from the Library

The disk button in the header of a library design (announced as Export .asc) works
differently, and its hover note says so: "Save this design as an
.asc file: the original from the library when it has one, else a file rebuilt from its
cutting instructions. Edits in the editor are not in it."

- If the design has an original `.asc` file attached, that exact file is
  exported byte-for-byte.
- If it does not, the app reconstructs one from the design's stored angle
  table. A reconstructed file always has placeholder mast distances (all
  zero) and is stamped with a "RECONSTRUCTED" note at the top of the
  file, saying plainly that mast distances are placeholders and were not
  part of the original stored data. The message then reads "Exported
  cutting instructions rebuilt from the angle table to ‹path›. Their mast
  distances are placeholders: see the RECONSTRUCTED note in the file." Do not treat a reconstructed
  file's masts as real cutting depths — solve it properly first.
- For a design of a remote library it saves the `.asc` stored there. Without one
  the button is grayed out, because a new file is made only from a design in
  your own library.

## Editing the Instructions as Text

In the Advanced interface choose **Edit > Edit as Text...** to see the open design's cutting
instructions as `.asc` text in a box, change them by typing, and turn the
changed text back into the design. The Simple interface leaves the menu item out; the command
palette (Ctrl+K) opens the dialog in both interfaces. It is the quickest way to renumber a
whole crown, paste a run of tiers from another design, or read a design the
way a cutter's sheet reads.

**What the text is.** Exactly what **Export Edited .asc...** would write: the
refractive index the design is cut for (a material's own, or the one you
typed), every tier's mast freshly solved from the design as it is now, and a
concave tier as a footnote line. If the design does not solve, the dialog says
so instead of showing depths that are not real; fix the design first.

**What the text leaves out.** A line under the intro, starting *Not in this
text:*, names what an `.asc` file cannot hold for this design: tier notes,
cheater offsets, depth and width targets, tier relations, concave tiers, and
always the preform, the material and the girdle width. These are not lost by
opening the dialog. Tiers you keep by name keep them (see Apply below). Tier
frosting (Chapter 4) is not named in that line, because it is not a field the line
could list: an `.asc` file has no frosting, but Apply keeps the frosting of every
tier that stays, and a deleted tier takes its frosting with it.

**The live check.** A moment after you stop typing, one sentence under the
box says whether the text can be used. A problem is shown in red with its line
number, for example "Line 7: ..." — a missing field, a word where a number
belongs, no gear or symmetry line, an angle outside -90 to 90 degrees, or an
index that is not on the gear. When the text is fine, the dialog lists what
**Apply** would change and what it would lose or ignore, so you see the cost
before you pay it.

**Apply** changes the design in one step. **Undo** takes the whole text edit
back at once, and the History tab shows it as one entry,
"Edit instructions as text". Because the text carries no tier ids, tiers are
matched by name; a renamed line is matched by its angle and indices, and when
the number of tiers has not changed, by position. A tier that stays keeps its
note, cheater offset, depth target, relation and meet rule. The exceptions are
stated in the summary before you apply:

- A tier whose line you delete takes its note, offset, target, relation and
  frosting with it, and a relation that read a deleted tier is dropped.
- If you change a tier's depth in the text, its depth target is dropped, and a
  changed mast or a changed `G` instruction pins the tier to what you typed,
  the same way opening that `.asc` would.
- A tier whose angle follows a relation keeps the relation's angle; an angle
  typed on its line is ignored.
- Changing the gear takes the new gear as written, and any index that falls
  off a smaller wheel is refused with its line number. The index numbers are
  not rescaled to the new gear.
- While the design has a concave tier, the gear cannot be changed in the text
  at all. The concave tiers are not in the text, so they could not follow the
  new gear: tooth 24 is 90 degrees on a 96-tooth gear and 45 degrees on a
  192-tooth one. The message names the concave tiers and sends you to the
  design settings, which change the gear and move the concave tiers with it.

The preform, the material and the concave tiers are never changed by Apply.
The selected tier stays selected, unless the text removed it.

**Revert** writes the text again from the design and drops your edits. Closing
the dialog with edits that were not applied asks first.

If the design changes while the window is open, for example by Undo or by
opening another file, a text you have not edited is written again. An edited
text stays as it is; the line under the box says that the design changed, and
**Revert** writes the new design's text.

**Compare With...** lays the text in the box against another text, line by
line: **Saved File on Disk** (the `.psdd` file the design was last
opened from or saved to, shown as the text it gives; for a design that came
from a plain `.asc`, that file's text; a design never saved has nothing to
compare with and says so) or **Baseline** (the design kept by Set as Baseline or
automatically when the design opened; see Chapter 14). A line only in the box is marked
**added** and shows only a new line number; a line only in the other text is
marked **removed** and shows only an old line number, so the two can be told
apart without the green and red tint. Long runs of unchanged lines fold into
"N unchanged lines", and a count of added, removed and unchanged lines sits
above the list. Choose **Back to the Text** to return to editing; the text is
exactly as you left it.

## `.gcs` — Gem Cut Studio Export

**Export as Gem Cut Studio (.gcs)...** writes the same cutting instructions
**Export Edited .asc...** would write, as a Gem Cut Studio `.gcs` file. In the
Advanced interface it stands in the command bar's **File** menu and in the File menu at the top
of the window; the command palette (Ctrl+K) offers it in both interfaces. It re-solves the
design first and asks the same question about a stone that is not closed as the `.asc` export. For a design in the library, the **...** button
in its header opens a menu; in the Advanced interface it holds **Export Gem Cut
Studio File**. It writes the original `.gcs` file unchanged when the design was
imported from one, and otherwise, for a design in the local library, builds one
from the attached `.asc` or `.gem` file. A design with no such file has no
depths to build a `.gcs` from, so the program asks you to load it, solve it and
export it from the editor. The app computes every facet's polygon
from the facet planes and rescales the stone the way Gem Cut Studio does. It
follows the file description that Gem Cut Studio publishes for its version 1.1.
A `.gcs` file holds the facets of the stone, not everything the editor knows:
a concave tier is written as footnotes only (Chapter 16), and an angle that
follows another tier is written as a plain angle. The `.psdd` file keeps both.
Frosted tiers and
facets (Chapter 4, "Frosting a Tier") are written the way Gem Cut Studio states
them, and a frosted tier or facet stated in a `.gcs` file comes back when the
file is opened or imported; `.asc` has no notation for frosting.

A refractive-index range that a designer states in a `.gcs` file (its `ri_min` and
`ri_max`) comes with the file into the design, where it is preselected as **From File**
(Chapter 6, "The RI Range Field"). The export writes `ri_min` and `ri_max` back only
when the design's range is the designer's own statement, typed or from a file. The
Pleochroma estimate is never written into a `.gcs`.

## Opening `.gem` and `.gcs` Files in the Editor

**Open...** also accepts a GemCAD `.gem` file or a Gem Cut Studio `.gcs`
file. The design is converted to `.asc` cutting instructions exactly as Import
converts it (Chapter 1) and opens like a plain `.asc` with no `.psdd` design file
(frosting stated in a `.gcs` is applied to the opened design). The
window title names the file you opened, but the design is recorded under
`<name>.asc`: **Save** asks where to write a new `<name>.psdd` and never
overwrites the `.gem` or `.gcs`. Anything the
converter noted (a preform that is not converted, a hidden tier, a missing
refractive index) is listed in the toast.

The same conversion applies to designs in your library. When a design's attachments
include no `.asc` but do include a `.gem` (or, failing that, a `.gcs`), **Load
Selected**, the picture of a library design and the library of a coordinator all
build the design from that file's real facet geometry instead of the
placeholder angle-table reconstruction, and the disk button in the header of a
library design writes the converted cutting instructions. A file that cannot be read falls
back to the angle table exactly as an unreadable `.asc` does.

## `.psdd` — This App's Own Native Format

`.asc` has no place to record everything this editor tracks: the rough's
shape and size, exactly how each tier's meet is stated (not just a
free-text instruction), which tiers are deliberately detached from their
symmetric family, the real-world girdle width in millimeters, and your
chosen material/specific-gravity settings.

The `.psdd` design file keeps all of that, and it is one
self-contained file: every tier in full (angle, indices, meet
constraint, name, notes, cheater offset, target, relation and frosting), the rough, the material
(including a custom material's own numbers), the design's header lines, gear,
symmetry and refractive index, the girdle width, and a short readable trail of
descriptions of your edits (not an Undo history: Undo starts empty when the file
is opened, Chapter 18). Nothing else has to sit beside it, and nothing else is written
when you save. It is plain text, so you can open it in a text
editor and read it. Its first line names the format, which is how the app
tells it apart from every other file.

**A custom material's Color Pattern travels with the design.** When the design's
material is a custom material that has a Color Pattern (Chapter 29), Save also
writes that pattern into the file, next to the material's numbers. Open the file
on another computer and the stone is drawn with the data from the file. The
design then names the material “‹name› (from design file)”, beside a material of
the same name that you have. A design of your library takes your library's
material of that name, as its preview image does, and uses the data in its file
only when the library has none. A design on a built-in material never carries one.

Click **Save** (or press Ctrl+S) to write it. The first time, a Save As
dialog offers `<name>.psdd` (the extension is added if you leave it
off); after that, Save writes straight to the same file. **Save As**
always asks, and from then on the design belongs to the new file. Every save
writes `.psdd`.

- Saving keeps the file's previous version as `<name>.psdd.bak`
  alongside it — one generation back, so a second save overwrites the
  previous `.bak` in turn. The new file is written to a temporary name
  first and swapped into place, so a failed or interrupted save never
  leaves a half-written design. **Save As** over a design that has a backup asks before it replaces both, under the heading "Replace the Backup Too?".
- A design you opened through a symbolic link is saved into the file the link
  leads to, with the backup beside that file; the link stays.
- If another program changed the file since you opened or last saved it, Save
  asks first, under the heading "File Changed on Disk". **Replace File** keeps
  the other version as `<name>.psdd.bak`; **Cancel** writes nothing.
- The file never replaces your `.asc`. To hand the plain cutting instructions to
  another cutter or program, use **Export Edited .asc...** (above). Such an export
  re-solves the design and writes the tier names with every run of
  whitespace turned into a single `_` (so *Crown Main* reads *Crown_Main*
  in the `.asc`); the `.psdd` file keeps the name you typed.
- `.asc` has no field of its own for a cheater/azimuth offset (Chapter 4),
  so an exported `.asc` carries a tier you have offset with its index-wheel
  position(s) shifted by a fraction of a tooth instead — `offset_deg / 360 *
  gear teeth`, added to each of that tier's indices and rounded to three
  decimal places. The `.psdd` file stores the offset itself.
- `.asc` also has no way to say that one tier's angle *follows* another's
  (a relation — Chapter 34). An exported `.asc` writes every such tier's
  current angle as a plain number; the relation stays in the `.psdd`
  file only.
- A tier cut to a picked corner (Chapter 13, "Picking a Meet Point") is
  written to an `.asc` with the names of the corner's tiers and its depth;
  the three picked facets stay in the `.psdd` file. A `.gcs` file holds the
  finished facets, so it shows the same stone.

A design that does not solve yet, or has no tiers, can still be saved. **Save**
writes it as a *draft*: the file records that the design did not solve, and
holds every tier as you set it. The message says what is missing, for example
"Pavilion has no anchor: set one of its tiers to Center Point, or give one a
depth or a girdle thickness." Opening a draft brings back its tiers exactly, so
nothing is lost by parking a design.

A design with more facet planes than the solver can verify (currently more
than 400 total planes) is saved the same way, as a draft, rather than being
rejected outright. Bring it down to 400 planes or fewer (or split the design)
to get real cutting instructions out of it.

### Opening a Design

Choose **File > Open...** and pick a `.psdd` file, or take it from the File menu's **Open Recent** submenu. The app
looks at what the file holds, not at its name, so a design file opens as one
whatever it is called. A file saved by a newer Pleochroma is refused with a
message; export an `.asc` there to hand the design on.

You can also open a design straight from the operating system. Starting the
program with a file as its argument — `pleochroma-cut "C:\designs\round.psdd"`
— opens that file once the window is up; a `.asc` (or `.gem`/`.gcs`) given
the same way opens like **Open...** on that file. This is what a double-click on a
`.psdd` file does once your system knows the file type. A design named this way is opened instead of the "Recover Unsaved
Work?" or "Reopen Last Design?" offer; a leftover autosave stays where it is
and is offered at the next normal start. On Windows and Linux each launch opens
its own window: a second double-click does not hand its file to a window that is
already open. On a Mac the design opens in the window that is open, after the
question about unsaved changes.

The File menu's **Open Recent** submenu lists the design files you have saved
or opened, newest first, so you do not have to hunt for a file picker to get
back to one.

## What Save Does to Your Library

**Export Edited .asc...** writes a file and never touches your library. **Save** does
both: it writes the `.psdd` file, and then it adds the design to your library or
updates its entry there, every time it succeeds. The entry gets the cutting
instructions and the `.psdd` file, and the program opens the `.psdd` file whenever an
entry has one.

- A design that is in your library already, because you loaded it from there or saved
  it before, has its entry updated.
- If the entry was deleted meanwhile, the design is added again, and a message says
  "This design was no longer in the library (it may have been deleted), so it was added as a new one."
- The first **Save** of a design that is not in your library adds it. That holds for a
  design from a remote library too (see "What a Design Loaded from a Remote Library Does
  on First Save").
- When your library already holds another design under the same file name, that design
  is left alone and a message says so. Import the file to add yours beside it.

The file is written first, so a problem with the library never harms it. A message then
reads "The file is saved, but the library was not updated: ‹reason›.", and the next
**Save** tries again. When all went well, the message names only the file.

### What a Save Update Deletes

When **Save** updates a design that is already in your library, it also deletes its
preview images and tilt curves, because both show the stone from before the change. They do
not come back by themselves at once: the design's card shows a placeholder again, and a
performance filter (Chapter 2) measures the curves when it needs them. Right-click the
card and choose **Generate Previews** or **Compute Tilt Curves** when you want them back.

## What a `.psdd` File Carries Besides the Design

A design file is meant to be handed to someone else and still make sense, so
besides the tiers it keeps the facts about the design that cannot be worked out
again from them:

- *The descriptive facts*: the title, the designer, where the design was published, its
  shape, notes, tags, license and copyright, when it was made and last saved, and whether
  you ignored it or left it out of future plans.
- *The RI range*, when you typed one or the file states one (Chapter 6).
- *The stone effects*: inclusion haze, crystal axis, frosted girdle, edge rounding,
  inclusions, play-of-color and surface finish (Chapter 33, and Chapters 25 to 28), frosted
  tiers and facets (Chapter 4, "Frosting a Tier"), and the girdle width. A file that states
  none of them opens with all effects off.
- *The orientation rule* a stone was planned under in the Rough Planner (Chapter 25).
- *A custom material* with its numbers, its gem data and its Color Pattern (Chapter 29).
- *Attached files*: the PDF, the original `.gem` and `.asc`, the diagram image and any
  other file, up to 64 MiB in total.

Of the stone effects only frosted tiers and facets reach a `.gcs` file, not the **Frosted Girdle**
switch; an `.asc` carries none of them.

Everything the file's own tiers and settings determine is *not* stored and is
recomputed whenever the file is imported: the length, height, table, pavilion
and crown ratios, the volume, the facet count, the angle-settings table, the
solid hull and extents, preview images, tilt curves, and any Rough Planner
results. An imported design therefore always shows figures that match its
geometry, never a stale copy.

On **Save**, the metadata comes from the design's entry in your library when it has one
(so edits you made in the library are written into the file; changing them there
also marks the open design as having unsaved changes), and from the
file you opened otherwise. If the entry was replaced or changed by another window or program since you loaded the design, Save leaves it out, says so, and writes the title, marks and files the design came with. Fields the library has no column for (notes,
license, copyright, the id, the creation time and anything in the file that this program
does not know) are kept exactly as they were loaded, and the id and creation time stay
the same from one Save to the next. Tags are written sorted. If the attachments
add up to more than the limit, the Save stops with a message instead of leaving
a file out.

On **Import**, the title, designer, source, shape, competition, PDF and `.gem`
names, tags and marks fill the new design in your library, the diagram image becomes its
diagram image, and every attachment is attached to it. The design file
itself stays attached too, so the fields the library has no column for travel with
it. Importing a changed file of the same design replaces the design in
your library; importing an unchanged file changes nothing.

## What the Library Keeps About a Design Besides the File

The design file holds the design and nothing else. Some things you make *around*
a design are kept in the library database on this computer instead, so they never
change the design file:

- the variants you save (named copies of the design that you can come back to),
- the cutting steps you have marked *done*, and
- the lighting you chose for the design.

The library knows which design these belong to by the design's *id*, which stands in
the file. Every design has an id from the moment it opens:

- A `.psdd` file that has an id keeps it. Opening and saving
  never changes it. This holds for a recovered design too: its autosave carries
  the id, so you find its variants, progress and lighting again.
- A design file without one, and a `.asc`, `.gem` or `.gcs` file opened from disk,
  are given an id worked out from where the file is. Open
  the same file again and you get the same id, so its variants, progress and lighting are
  still there even if you never saved it. The next **Save** (or autosave) writes the id
  into the `.psdd` file, and from then on the file keeps it wherever you move it.
  If you move or rename a file that has no id yet, it counts as a different design until
  you save it.
- A design from a remote library and a new design get a new id each time they open.
  The next **Save** writes it
  into the `.psdd` file. If you never save such a design, the id is gone when you
  close it and anything kept under it can no longer be found.
- A design you load from your library whose attached file has no id is given one worked
  out from its entry there, so loading the same design again finds the same variants,
  progress and lighting. Once you save it to a file, that id is written into the file.
- **Save As** keeps the id. The copy is the same design, so it shows the same variants,
  progress and lighting as the original.

All of this stays on this computer. Copying a `.psdd` file to another computer
takes the design, but not its variants, progress or lighting. Deleting a design from the
library does not delete them either, because the design may still exist as a file.

## Confirming a Save When the Design Is Not a Closed Solid

If you click Export Edited .asc or Save (or Save As) while
the design does not currently solve to a closed solid, the app does not
silently write a broken file. A dialog headed "This Design Is
Not a Closed Solid" appears, showing the same problem text the status
strip already shows (Chapter 5) followed by "Save anyway? The written file
will note this in its own header." (or "Export anyway?" from the export
path).

- The dialog carries a **Don't Ask Again** tick for the save question; ticking it
  and accepting writes such files without asking from then on.
- Clicking **Cancel** cancels the save/export entirely — nothing is written,
  and there is no toast, since this was your own deliberate cancel.
- Clicking **Save Anyway** (or **Export Anyway**) writes the file anyway, with a leading header line
  stamped into it: `NOT A CLOSED SOLID -- <the same problem text>`. This
  stamp is idempotent (saving an already-stamped file again does not add
  a second copy) and is a separate marker from the `RECONSTRUCTED` header
  an export from the library without an original file gets (above) — the two
  never both apply to the same export.

## Autosave and Recovery

An autosave runs automatically every two minutes while there are
unsaved changes, to its own recovery file, a `*.autosave.psdd` file whose
name carries the design's id, its session and its revision, stored next to
this app's own settings file (Chapter 1), never beside your real design files.
It is a complete `.psdd` file (File > Open can read it), written whether or
not the design currently solves, and an error of the write is announced once,
not on every tick. It never overwrites the design you last deliberately
saved, and it does nothing at all while the design has no unsaved changes.
A running solve does not hold it up. The file goes when there is no unsaved
work left: when you save, within two minutes after you undo back to the saved
state, and when you answer **Discard**.

If the app finds a leftover autosave file the next time it starts (a sign
the previous session did not shut down cleanly), it offers to recover it
*before* offering to reopen your last design — a dialog headed
"Recover Unsaved Work?" with the message "The previous session ended
without saving. A recovery file is still on disk: `<path>`", and buttons
**Recover** / **Not Now** / **Delete**. **Not Now** leaves the file where it
is, and the next start offers it again. Choosing **Delete** instead removes
exactly that one offered autosave file immediately, without opening it.
(With no leftover autosave, the same dialog instead offers to reopen your
most recently used design file that is still on disk, headed "Reopen
Last Design?" with **Reopen** / **Not Now** / **Discard**. **Not Now**
asks again at the next start. **Discard** removes that design from
**File > Open Recent**, so it is not offered again; there is no Delete,
since that file is your own real save, not a recovery snapshot, and it
stays where it is. A recent design that is no longer on disk, such as one
opened from an archive's temporary folder, is skipped. A drive that does not
answer within a few seconds counts as missing.)

A recovered autosave is never a place Save writes back to: the first Save
asks for a file name and suggests the design's own. The recovery file is
removed once you have saved or discarded the recovered design. An autosave is
self-contained: it carries every tier, the material, offsets and
notes, so recovery never asks for an `.asc`.

## What a Design Loaded from a Remote Library Does on First Save

A design from a remote library (Chapter 10) belongs to no entry of your own library, so
its first **Save** always adds a new design there, as for a design you made yourself.
Every later **Save** updates that entry. The design in the remote library is never changed.

## Other Exports

The cutting sheet and the diagram as files: Chapter 36.

## Unsaved Changes

While the design has edits that have not been saved, the window title
shows a leading `* ` and the status strip (Chapter 5) shows a permanent
amber **UNSAVED** badge, so you are never in doubt about whether the file
on disk matches what is on screen. **New Design...**, **Load Selected**,
**Open...** and closing the window ask first while there are unsaved changes,
instead of dropping them.

Separately, an autosave runs every two minutes while there are unsaved
changes and offers to recover itself on the next launch if the app did
not shut down cleanly — see "Autosave and Recovery" above for the file
location and the recovery dialog's exact wording.

## Which Format to Use

| You want to... | Use |
|---|---|
| Hand the plain cutting instructions to another cutter or program | **Export Edited .asc...** (editor) |
| Keep working on this design later in this app, with everything preserved | **Save** (a `.psdd` file) |
| Get the design's original file back out unchanged | The disk button in the header of a library design (when an original is attached) |
| Hand the design to a Gem Cut Studio user | **Export as Gem Cut Studio (.gcs)...** (Advanced interface, or the command palette) |

Save is the safer everyday choice while you are actively working on a
design: the `.psdd` file holds the whole design, including everything
a plain `.asc` has no field for, and you can produce a fresh `.asc` from it
at any time with **Export Edited .asc...**. Keep an `.asc` export if another
program or cutter needs the cutting instructions — a `.psdd` file is only for this
app.

## Where Exported and Saved Files Go

Export Edited .asc and Export .asc open a normal Save As dialog every time
you click them, and so does the first Save of a design (and every Save As) —
you choose the destination folder and filename yourself, and
the app does not remember a fixed export folder the way the high-resolution
image export does (Chapter 9). Cancelling either dialog writes nothing at
all; there is no fallback location it quietly writes to instead.

These dialogs start in your exports folder: the folder you chose for pictures
(Chapter 9), or, when you have not chosen one, a folder named `exports` in the
folder the program was started from, if there is one. It is only the place where
the dialog opens; nothing is written there until you say so.

## Next Steps

Continue to Chapter 12 for a consolidated troubleshooting list and a
summary of the app's current limitations.
