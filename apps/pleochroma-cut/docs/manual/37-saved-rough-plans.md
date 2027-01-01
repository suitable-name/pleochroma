# 37. Saved Rough Plans

## What You Will Do

- Save a plan, or one layout of it.
- Open it again and see what changed in the library.
- Hand it on as a file.

Plans are saved in your library database, so they survive restarts, and they can
be exported as files and imported again. Saving is always your explicit choice;
the planner does not save anything by itself.

## Saving

Click the **star** on the layouts you want to keep. The primary button in the footer
of the Layouts tab then reads "Save ‹N› Starred..." (with the number of stars); with
nothing starred it reads **Save All...** and saves every layout. Ctrl+S does the same
as that button. A name row opens inline above the footer. Its title says what is about
to be saved, "Save 3 starred layouts" for the starred ones or "Save all 10 layouts". It
suggests a name built from the shape, size and material and today's date, such
as "Pebble 18x11x10 mm Aquamarine 2026-09-30" or "Cylinder Ø12x30 mm Quartz
2026-09-30". Edit the name, then press Enter or **Save** (Esc or **Cancel**
discards). A confirmation reads `Saved 3 layouts as "...".` It shows in the Layouts tab and at the top of the Saved
Plans tab.

The questions the planner can ask you (whether to overwrite a saved plan, and
"Replace ... Unsaved Layouts?" when you plan again) show as amber
cards in the Layouts tab.

A saved plan contains the model and the settings *the layouts were planned for*
(not whatever is in the left column now), the material and weighed carat, whether
the plan used the current filter or the whole library, and every starred layout
with its cut plan and the exact place of every stone. It also records each used
design's title and a fingerprint of its shape. It does not record which designs
were excluded from planning: that belongs to the library, not to a plan. You
cannot save while a plan is running: the save button is grayed out and
Ctrl+S does nothing until it finishes or you cancel it.

## The Saved Plans Tab

The "Saved Plans · ‹N›" tab (or Ctrl+O) opens the list in place of the layouts;
the **Layouts** tab returns. Switching between the two keeps the scroll position of
each. Each plan is a card with its name, a summary such as *Pebble · Aquamarine · 3
layouts*, its date and a ⋯ menu. A double-click on a card opens the plan. The menu
has:

- **Open** — loads the plan (see below).
- **Rename** — edit the name in place (the field starts with the current name
  selected); **Save** or Enter applies it. The field closes when the list has
  refreshed with the new name, so a name the planner refuses stays open beside its
  message.
- **Export** — write the plan to a file (see below).
- **Delete** — asks `Delete "<name>"? This cannot be undone.` first; **Yes, Delete** confirms.

**Import...** at the bottom of the list loads a file. Notes and errors from the
saved-plan actions (a plan opened or exported, a file refused) appear directly
under the list's heading; a note about designs that have changed is shown in amber.

## Opening a Saved Plan

**Open** puts the plan's model, settings (both limits and the losses), weighed
carat, material and choice of candidate designs (the filter scope or the library
scope; a file without that choice reads as the filter scope) back into the
left column (the model as one undo step, so you can undo your way back), and
shows the saved
layouts in the Layouts tab exactly as they were saved, with a slim card above them: `Saved
plan "..." · 2026-09-30 · Re-Plan uses the current model and settings`, with a **Re-Plan** button. The layouts are shown
from the file; nothing is recomputed. Select any layout and the 3D view shows its
stones just as they were saved. A design that is excluded from planning today is
shown like any other, with all its stones; its card says "Left out of future plans".
A plan whose scan was
repaired on import shows a **Saved with the plan, repaired on import** finding in the
import report.

**Re-Plan** in the card re-plans with the current model and settings, the ones
in the left column now (the loaded ones unless you have changed them since), using
today's library and today's exclusions: a design you excluded after saving is left
out of the new plan, and one you restored is back in. If the layouts on screen
are not saved, the planner asks before replacing them (see Chapter 24, "Planning"). If the
plan's material is no longer in your material list, the planner says so and keeps
the material that is selected now.

You cannot open or import a plan while a plan is running: the **Open** and
**Import...** buttons are grayed out until it finishes or you cancel it, and a
request that still gets through is refused with "Wait for the running plan to
finish, or cancel it, first."

## When the Library Has Changed: The Status Chips

A saved plan stores each design's entry number and a fingerprint (its length to
width, height to width, and volume to width cubed). On opening, every design is
checked against the library, and a chip on its design card says what was found; the
chip is short and the full wording is on the line under the design's name:

- *deleted* ("design deleted", red) — the design is no longer in the library. Its name is
  no longer a link, and in the 3D view its stones are drawn as plain gray boxes.
- *changed* ("design changed since saved", amber) — the design is still there but its shape
  no longer matches the fingerprint (to within a millionth). It is drawn with its
  current shape, which may no longer match the sawn box the plan was made for.
  A design that has never been measured cannot be compared and counts as unchanged.
- *by title* ("matched by title", cyan) — the entry number is gone, but exactly one design in
  the library has the same title (capital letters ignored) and the same
  fingerprint, so the planner uses that one. This is how a file exported from
  another library finds its designs.

## Export and Import

**Export** on a saved plan asks where to write it. The suggested file name is the
plan's name with `.psrd` after it (Pleochroma Suite Rough Document), with characters
that file names cannot hold replaced by underscores; a name you type that does not
already end in `.psrd` gets `.psrd` added. The dialog's file filter reads "Pleochroma rough
plan (*.psrd)".
The file is plain text (TOML inside), named after the plan as it is called now, so a
rename is exported.

**Import...** reads such a file (up to 16 MB). Its dialog lists `*.psrd` first and
`*.toml` second ("Rough plan (*.toml)"), so a plain `.toml` file that holds a rough plan
imports too. It stores the file as a new saved plan under
the name in the file, and opens it, with the status check above. A file that is
not a rough plan is refused, and so is one from a newer program ("This plan was made
by a newer Pleochroma ... Update Pleochroma to open it."). A file with an invalid
value is refused with the name of the field that is wrong.

An exported plan carries the stone orientations when it has them, and an import stores
them with the new plan, so the planner shows the stones in the same orientations. A
file whose orientation names a stone the plan does not have is refused with the file
named, and nothing is stored.

## Next Steps

Continue to Chapter 24 to read a layout, or Chapter 3 to load one of its designs.
