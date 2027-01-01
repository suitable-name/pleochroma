# 1. Getting Started

## What You Will Do

This chapter introduces the application, its main window, and where it keeps
your files and settings, so you know your way around before you load your
first design.

## What the Application Is

Pleochroma Cut (this manual calls it *the diagram editor* or *the
app*) is a desktop program for lapidaries — gem cutters — that does three
things:

1. It is a *library browser*: it stores a library of faceting designs
   (cutting diagrams) and lets you search, filter, and inspect them.
2. It is a *spectral renderer*: it can show a physically based 3D render of
   any design in the library, in a chosen gem material and lighting, and
   report optical performance figures such as brilliance and fire.
3. It is a *cutting-design editor*: it
   also lets you build a new design from scratch, edit an existing one facet
   tier by facet tier, solve it (work out the actual cutting depths), and
   check or improve its optical performance before you ever touch a lap.

The window title bar reads "Pleochroma Cut", plus the currently loaded
design's name once one is open, and the top-left corner of the window
carries the same "Pleochroma Cut" name next to a small gem icon.

## The Main Window

A *menu bar* (File / Edit / View / Library / Help) runs above everything else.
**File** has **New Design...**, **Open...**, an **Open Recent** submenu of design
files you have saved or opened (Chapters 3 and 11; grayed out while the list is
empty), **Save**, **Save As...**, **Export Edited .asc...**,
**Copy Cutting Instructions**, **Export as Gem Cut Studio (.gcs)...** (Advanced
interface), **Render Jobs...** (Chapter 23) and **Remote Rendering...**
(Chapter 10). The **File** button of the command bar (Chapter 3) opens a menu of
its own: it adds **Load Selected**, the cutting sheets and the diagram picture,
and it has no **Save As...**, **Open Recent**, **Render Jobs...** or
**Remote Rendering...**. Edit mirrors Undo/Redo, each says what it
will actually do once there is something to act on, and also opens
**Edit as Text...** and **Angle Sweep...** (Advanced interface only),
**Cutting Mode...** (Chapter 20), **Preferences...** (Chapter 17) and the
**Command Palette... (Ctrl+K)** (Chapter 19); View opens the side panel on its
**Stone Properties...**, **Lighting & Environment...** and **Render & Output...**
tabs (Ctrl+Alt+1, 2 and 3) and shows or folds the panel away; Library runs the
batches over the whole library (Advanced interface), opens the Rough Planner with
**Plan Rough...** (Chapter 15) and has a **Selected Design** submenu with actions
for the design you selected (Chapter 2); and Help → User Manual
opens this manual in a help window of its own, with a chapter list, search, Back and
Forward (the section *Help Inside the App* of the manual's `README.md` says more). Help → **Help for
This Screen** (F1) opens the manual at the page for whatever is on screen.
Appendix B lists the keyboard shortcuts that work alongside it. While the
open design has unsaved changes, the window title carries a leading `* ` so
you always know at a glance whether the file on disk matches what's on
screen (Chapter 11).

![The main window with the design library on the left and the path-traced picture of the selected design.](../../../../assets/main.png)

Below the menu bar, the window is divided into three areas:

- A *top toolbar* running the full width of the window: the app name, a
  status line, the library badge and a small **Simple | Advanced** pill on the
  left, then a search box, a Shape filter, a Gear filter,
  a Filters button (for the advanced range filters) and an Import button on the
  right. Remote rendering is set up from **File > Remote Rendering...**
  (Chapter 10).
- A *library list* on the left, listing every design that matches your
  current search and filters. You can collapse this list to a thin rail to
  give the picture more room, using the collapse control at its edge;
  click the rail to bring the list back.
- A *detail area* on the right, which shows the design you have selected.
  This area has its own header (title, designer, shape, and a menu of
  per-design actions) and, at its right end, the *places segment* with three
  places:
  - **Design** — the stone and its design in one place: the picture of the
    stone (Chapter 2) with a side panel of four tabs, **Tiers** (the cutting-design
    editor covered in Chapters 3–8), **Stone**, **Lighting** and **Render**.
    The app always starts on Design in its Solid view; choose **Path-Traced** on the
    picture's view switch to see the traced picture.
  - **Cutting Instructions** — the step cards of every facet's angle, index and
    notes, filterable to All Steps / Pavilion / Crown, with **Copy as Text**,
    **Print / PDF...** and **Start Cut Mode** (Chapters 2 and 20).
  - **Files & Downloads** — the original files attached to the design in the
    library (usually the source `.asc`), as cards with **Save a Copy...**,
    **Open** (for a file with a web address) and a button that copies that
    address. Below them, the row "Make:" makes new files: **Picture...**,
    **Tilt Video...**, **Cutting Sheet (PDF)...**, **Edited .asc...** and, in the
    Advanced interface, **.gcs...**. The cutting sheet, the `.asc` and the `.gcs`
    are made from the design open in the editor. **Open Exports Folder** shows
    the folder your exports go to.

**Simple or Advanced.** The **Simple | Advanced** pill in the top toolbar chooses
how many controls the app shows: Simple shows the controls most designs need,
Advanced shows every control. Change it any time; it only hides or shows
controls and never touches your designs. A new installation starts in Simple.
An installation that already has saved settings but no saved choice starts in
Advanced. The same switch is in Edit → Preferences... (Chapter 17), together
with the interface scale, high contrast and larger drag handles.

If a design has no cutting instructions recorded, the Cutting Instructions place
shows "No cutting instructions recorded for this design". If it has no attached
files, Files & Downloads shows "No files or GemCAD data attached to this design".

## Starting from Nothing: The Empty State

The Design place (Chapter 3) before any design has been created,
loaded or opened shows over its picture a card grid titled "Nothing to Show Yet" instead of a
blank picture, with five ways in and a link to the tutorials. Once a design exists the grid is gone for good -- a brand-new design with
no tiers yet shows its preform with a small "no tiers yet" hint and a
**+ Add Tier** button instead. Every card can be reached with Tab and pressed
with Space or Enter, and the **?** in the corner opens this section:

- **New Design...** opens the New Design dialog (Chapter 3), with a template
  gallery in three sections: **Shapes** (the five everyday outlines: round
  brilliant, oval, cushion, emerald step cut and princess), **Round Variants
  and Teaching Designs** (a shallow and a deep round brilliant and two
  teaching designs) and **Blank** (the Empty design). Every card with a stone
  shows a small solid picture of it, drawn in the background the first time
  you open the dialog (the picture tile stays empty for a moment until it is
  ready). Picking a stone lets you choose the material, the index gear and
  the stone's width in millimeters before you create it; Chapter 7 describes
  the options. Every card is selectable.
- **Start from a Library Design** takes you to the library list and puts the
  cursor in the search box; a hint line under the cards tells you to type a name
  and click a design in the list, which opens it for editing (Chapter 3). It is grayed out while a guide step has file actions locked.
- **Open the Worked Example** opens the in-app guide panel at its first step,
  which walks you through building Chapter 7's stone yourself: an Empty design
  from the New Design dialog, then the girdle, pavilion, crown and table tier
  by tier. (For the finished stone in one click, pick the dialog's "Standard
  Round Brilliant" template instead.)
- **Open Recent** shows your four most-recently-used design files -- the top
  of the list File > Open Recent keeps, which holds up to ten.
- **Import a Folder** opens the folder picker straight away: choose a folder
  and every `.psdd`, `.asc`, `.gem` and `.gcs` file directly inside it is imported into
  your library, with the same progress and summary as an import started from the
  Import button in the top toolbar (see "Bringing Your Own Designs In" below).
  Subfolders are not included from this card; use the Import button's panel and
  turn on "Include Subfolders" first if you want them. It is grayed out while a
  guide step has file actions locked.

Under the cards, **Browse All Tutorials...** opens the tutorial browser (Chapter 22).

A design that arrives in the editor (a new one, one you open or reopen, or a
library design you open with Load Selected) brings up the **Design** place on its
**Tiers** tab, whichever place you were on, because that is where you work on it.
A click on a library design opens it where you are. Chapter 3 has the
details.

## The Worked-Example Guide and the Keyboard-Shortcuts Overlay

Help > **Guide: New Design Walkthrough** (or the empty state's "Open the
Worked Example" card) opens a step panel beside the tier table of the Tiers tab
(floating near the window's bottom-right corner on a narrow window, another tab of
the side panel or the other places -- drag it by its header to move it), walking
through Chapter 7's worked example one step at a time. Each step lists
numbered actions, outlines the control it is about, moves on by itself once
its goal is reached, and locks the controls it does not need. The ▾ button
collapses it to a small "Guide · Step N of M" pill. Close it any time with the
× in its corner -- that unlocks everything -- and reopen it from the Help menu.

Help > **Keyboard Shortcuts** (or press **?** with no text field focused)
opens an in-app list of every shortcut in Appendix B -- both are generated
from the same table, so they cannot drift apart from each other.

Every template in the gallery creates a design that solves and closes as a
solid; the gallery is deliberately small (nine templates) because each one is
verified to close, on every gear the dialog offers for it, before it ships. The
oval, cushion, emerald step cut and princess templates sit beside the round
brilliant in the Shapes section; a trillion (triangular) outline needs facet
topology the templates do not model yet. A design created from a template
starts as that template: undoing does not take it back to an empty design.

## Rendering on the Graphics Card

The program traces its pictures on the processor and, where it can, on the
graphics card as well. In the Advanced interface the **Compute** card of the
**Render** tab (Chapter 33) says what is used: its row **This PC** reads, for
example, "Tracing with CPU + GPU". The row **Engines** below it, where you
choose between them, is there when your copy of the program can use a graphics
card and this computer takes part in the live picture.

## The Design Library and Where It Lives

The library you browse and search is a local database file,
`facet_diagrams.sqlite`. The program looks for it in this order:

1. the file named by the `PLEOCHROMA_LIBRARY` environment variable, if set;
2. `facet_diagrams.sqlite` in the folder the program is started from, if a
   library already exists there;
3. otherwise your per-user application folder, next to the settings file
   (`%APPDATA%\pleochroma-cut` on Windows, `~/Library/Application Support/pleochroma-cut`
   on macOS, `~/.config/pleochroma-cut` on Linux). On the first start the
   library is created there.

Exported files do not go into the library. A copy of an attached file, an `.asc`
or a `.gcs` asks where to save it each time, and the window starts in your
exports folder: the folder you chose for pictures, or, when you have not chosen
one, a folder named `exports` in the folder the program was started from, if
there is one. A cutting sheet and a diagram ask each time too; their window
starts where your system puts it. Pictures, tilt videos and render jobs ask for
a folder the first time and then keep using it; **Change...** in their dialogs
picks another one (Chapters 9 and 14).

You can also point the app at a **remote** library (the design library of
the remote coordinator you have set up) instead of your local one — see
Chapter 10. A small badge next to the status line always shows which library
you are currently browsing ("Local library" or the remote's name), so you can
tell at a glance.

## Bringing Your Own Designs In

Click **Import** in the top toolbar to open the import panel. From there you
can:

- Click **Choose File...** to import one `.psdd`, `.asc`, `.gem` or `.gcs`
  file, or
- Click **Choose Folder...** to import every `.psdd`, `.asc`, `.gem` and `.gcs`
  file in a folder.

A `.psdd` design file with a `.asc`, `.gem` or `.gcs` of the same name beside
it is attached to that design instead of becoming a design of its own.

**GemCAD `.gem` files.** A `.gem` is GemCAD's own binary save file. Import
decodes its facet geometry (every facet plane, tier, name and cutting note,
plus the gear, symmetry, refractive index, headings and footnotes) and turns
it into `.asc` cutting instructions, exactly as if you had exported a `.asc`
from GemCAD. The design is stored with that generated `.asc` (named after the
file, e.g. `round.asc` for `round.gem`) *and* the original `.gem`, both
visible in the
Files & Downloads place. A `.gem` that also carries a CAM preform
imports without the preform; the summary says so.

**Gem Cut Studio `.gcs` files.** A `.gcs` is converted the same way: one
tier per Gem Cut Studio tier, with the index gear, refractive index, title,
author and footers carried over, and the original `.gcs` kept as an
attachment. Gem Cut Studio stores its designs rescaled to fill its
workspace, so the mast values in the converted cutting instructions are about
0.9 of what GemCAD would write for the same design; the shape is identical.
A hidden or guide tier, a missing refractive index, or anything in the file
the reader does not recognize is listed in the summary.

A file that cannot be read (a damaged `.gem`, a `.gcs` that is not valid
XML) is skipped with the reader's own explanation, and the rest of the folder
still imports.

If you want subfolders included in a folder import, turn on **Include
Subfolders (Set This First)** *before* clicking "Choose Folder..." — the
setting is read at the moment you click, not afterwards, so switching it
on and then choosing the folder is the only order that works. Cancelling
either file/folder picker does nothing; the panel just stays open with
nothing imported.

An import runs in the background, so the rest of the app stays usable. For
a folder import, the panel shows "file N / M" and a progress bar as each
file is done. When a design's geometry is measured during import (its
proportions, and a best-guess shape classification), that information fills
in automatically rather than being left blank. **Cancel** stops it after
the file it is working on; what was imported until then stays in the library.

When the import finishes, a summary dialog reports how many designs were
imported, plus any design that was updated, any file that was not imported
(e.g. a read error) and any notes about the files ("Notes: ..."). The dialog names at
most 8 files in each of those lists before switching to "and N more" — the
complete list always goes to the app's own log, this is only about keeping the
dialog itself from turning into a wall of file names on a large folder import.

When designs were imported, the library list is unfolded if it was folded, so
you see the new rows. The exception is the Design place with a design open in the editor: the
list stays folded and your design stays in the picture; the list then holds the imported
designs. While you browse another computer's library, the import goes into your local library
and the list does not change.

## Settings and Where They Are Stored

Your rendering and remote preferences (sample count, bounce cap,
exposure, lighting, the remote coordinator, saved lighting, and more — Chapters
9, 10, and 33 cover what each one does) are saved automatically to a settings
file, so they come back the next time you start the app. (The stone's width and
material effects are not among them: they are saved in each design, Chapter 33. The
open tab of the side panel, whether it is folded, and the Export and Tilt Video dialogs' last-used settings
are.) Its location
depends on your operating system:

| Platform | Settings file |
|---|---|
| Windows | `%APPDATA%\pleochroma-cut\settings.toml` |
| macOS | `~/Library/Application Support/pleochroma-cut/settings.toml` |
| Linux/Unix | `$XDG_CONFIG_HOME/pleochroma-cut/settings.toml`, or `~/.config/pleochroma-cut/settings.toml` |

You do not need to edit this file by hand — every control that changes it
has an on-screen equivalent — but if the file is ever missing, unreadable,
or damaged, the app starts with its defaults rather than failing to start.
Writes are saved safely (to a temporary file first, then swapped in). A
missing file is simply created. A damaged (unparseable) file is not
overwritten: the app first tries to keep a verified copy of it next to
itself (a `.corrupt` sibling), and only when that copy is verified does it
offer to enable saving. If the copy cannot be made or verified, the original
stays where it is, saving stays paused for the session with a recovery
notice, and nothing is recoverable from a copy, so recover the file by hand
before you enable saving. A single value the app cannot read falls back to
its default; a notice names it, and the original file is kept as a copy.
A file that cannot be opened, or whose main sections are not what this
version expects, also starts the session with saving paused, and a notice
says so. The notice has two buttons: **Retry Reading** looks at the file again,
and **Back Up and Enable Saving...** makes a verified copy of it first and then
lets the settings of this session replace it.

## Next Steps

Continue to Chapter 2 to search the library and view a design in 3D, or
jump to Chapter 3 if you already have a design open and want to start
editing it.
