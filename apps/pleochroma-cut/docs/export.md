# pleochroma-cut — Import / Export

How `.asc` files move in and out of the local library. For everything else see
[the README](../README.md).

For rendered pictures, the export dialog selects **Path-Traced** or **Ray-Traced**.
Ray-Traced freezes 1/4/8/16 AA taps and Fire with the job, finishes at that tap count,
and bypasses denoising; it does not use a progressive sample target. Path-Traced
keeps its spectral sampling and denoising controls. With "Stone Shadow" off and "Tray Reflection" at 0,
frozen Ray-Traced jobs use format 2 and Path-Traced jobs use format 1. The shadow alone makes a still
use format 3; any still with "Tray Reflection" above 0 uses format 4, with or without the shadow.
A job is written in the lowest format its content needs, and when several things apply the
highest rule wins. In order of precedence: Ray-Traced with color zones 10; a posed stone 8; a
moved stone 7; a turned HDR map 6; color zones 5; a tray reflection above 0 4; the shadow 3;
the Ray-Traced engine 2; anything else 1. A scene with effects (inclusions, a play of color or
facet surfaces), a camera roll, concave tools, frosted planes or material emitters, or a tilt
video over more than one axis, is raised to at least `format: 9` whatever its other content
(so a job with such content and a pose is still `format: 9`, and one that also is Ray-Traced
with color zones is `format: 10`). This build reads formats 1 to 10: a
program refuses a file whose format is above those it reads, and a hand-edited file that states a format below the
lowest its content needs is refused too.

What each rung stands for: a Ray-Traced job with color zones (the zones are saved in the job
file as `zoning`); a stone in a Stone Pose; a stone moved within the picture (its pan); a
turned HDR map (the map rotation above 0, or "Turns with the Camera" on; the rotation is saved
in the job file); color zones in any other job; a tray reflection; the stone shadow; the
Ray-Traced engine; and the Path-Traced engine. Pictures, tilt videos and jobs frame the stone
where the live view has it (its pan); library preview images stay centered. Pictures and jobs also draw the
stone in the Stone Pose that the picture of the Design place shows, whichever place starts the
export. Tilt
videos always show the stone as designed. An export with **Include Optical Diagnostics** is
refused while the stone is posed ("Optical Diagnostics cannot be combined with a Stone Pose").
A tilt video draws the tray reflection only when its **Tray Reflection** switch is on.
The app, its coordinator and the workers must speak the same protocol (see [remote-rendering.md](remote-rendering.md)). See the
[rendering manual](manual/09-rendering-and-export.md) for the approximation's limits.

**Import**: the Import Designs panel has **Choose File...** (one `.psdd`, `.asc`,
`.gem` or `.gcs` file) and **Choose Folder...** (every `.asc`, `.gem` and `.gcs` file in it,
and any stand-alone `.psdd` design file; the extension is
compared case-insensitively). The **Include Subfolders (Set This First)** switch
makes a folder import descend into the folders inside it; set it before pressing
**Choose Folder...**. Choosing runs the import immediately, with no path field and no
separate confirm step (apart from the replace question below); cancelling the picker
does nothing at all. The folder is scanned and the plan built on a worker; while one import is under way, no other can be started. A file whose name (compared without regard to letter case or the
Unicode form of an accented letter) matches an existing design under the same name is
settled against that name and its numbered siblings (`round.asc`, `round (2).asc`).
A file the library already holds changes nothing: its design keeps its pictures and curves.
A changed file of the same design replaces the design, and its pictures and curves are
deleted, so they can be made again. A different design is stored as a new row under the
first free numbered name. The import writes what you were asked about: a file or design file
whose content changed after the question is left out and listed, and where a design of the
same name was added, removed or edited meanwhile, nothing of that file is written and you are
asked again. The work happens on a worker thread, reporting `Importing N / M`
as it goes, so a large folder never freezes the window. A `.gem` (GemCAD) or `.gcs`
(Gem Cut Studio) file is converted to `.asc` cutting instructions, and the original
file stays attached to the design; an `.asc` is parsed via
`pleochroma_formats::asc::parse_asc` and saved through
`pleochroma_vault::local::import_asc`. A `.psdd` design file with cutting instructions of the same
file name (any letter case, `Gem.Asc` and `Gem.PSDD`) is attached to them and not
imported on its own; `Ring.asc` and `ring.psdd` belong together as well. A `.psdd` that is
not a valid design file is not attached, and the
summary says so. When a folder holds several files of cutting instructions of one name (`Cut.ASC`, `Cut.gem`,
`Cut.GCS`) they are one design: `.asc` is imported first in preference to `.gem`, then
`.gcs`, and the summary lists the others under "Left out". A `.asc`, `.gem` or `.gcs` file over 16 MiB and a `.psdd` over 96 MiB are not read; the summary names them. Two such files of one kind, possible
where the file system tells `Ring.asc` from `ring.asc`, are both imported. Per-file failures are
collected and reported in a summary rather than aborting the batch. When the import has finished, the
program asks whether to generate library preview images (see `import_preview_choice` in
[settings.md](settings.md)).

**Designs that update an existing design are asked about first.** A locally imported
design is keyed by `local://<file_name>`, and `diagram_entries.url` is unique. A
file with the name of a stored design is judged by its content: the same design
updates that design in place (the details you typed by hand are kept), and a
different design is stored under a numbered name beside it (`round (2).asc`); the
import summary lists both. Names that differ only in letter case or in the form of
an accented letter are the same name. Before anything is imported, an "Update
Existing Designs?" question says how many of the files share a name with a design
already in the library; **Continue** goes ahead and declining leaves the
library untouched. The question cannot be switched off.

### Metadata the `.asc` File Doesn't Carry

A GemCAD file stores the cutting instructions, not the finished stone's
proportions. Title, refractive index, index gear, facet count, symmetry order and
mirror symmetry come straight from the file; the rest is **measured from the
design's own geometry** at import, using the same reconstructed facet planes the
live view renders:

| Field | Source |
|---|---|
| `lw_ratio`, `hw_ratio`, `cw_ratio`, `pw_ratio`, `volume` | `pleochroma::geometry::stone_metrics::measure_solid`, stored as ratios over width (volume as `Vol/W³`, dimensionless) |
| `shape` | Classified from the girdle outline — see below |
| everything else | Left empty rather than guessed |

Nothing here is ever fabricated: when `measure_solid` cannot measure a design, the
fields stay empty.

**Shape classification is deliberately conservative.** It counts the design's
girdle facets (`pleochroma::geometry::girdle::classify_girdle_plane_indices`), because
the girdle outline *is* the silhouette a shape name describes. Twelve or more
sides at a near-unit length/width ratio reads as Round; exactly 3, 4, 6 or 8 sides
reads as Triangle, Square, Hexagon or Octagon. **Anything else is left blank.**
Oval, Rectangle, Marquise and Pear are never guessed among — telling them apart
needs outline curvature this does not measure, and a confidently wrong shape looks
authoritative in a way an empty one does not.

The count is used rather than the file's declared symmetry order for a
concrete reason: a round cut built from six repeats declares 6-fold symmetry, and
a fold-count rule calls it a hexagon. Its girdle has far more than six facets.

Shape is editable afterwards from the detail view, next to the title, populated
from `Database::get_unique_shapes()` — which serves the seeded canonical
vocabulary unioned with whatever shapes your library already contains.

**Export .asc**: if the selected design has an original `.asc` among its
attached files, that's exported byte-for-byte. That also holds for a design of
a remote library; without a stored `.asc` the button is grayed out there, because
a new file is made only from a local design. Otherwise, the cutting instructions are
reconstructed from the stored angle-settings table
(`pleochroma_vault::local::reconstruct_asc_schedule` → `pleochroma_formats::asc::to_asc_string`)
— the success message explicitly warns that mast distances in a reconstructed
file are placeholders, and the file itself carries a `RECONSTRUCTED` header
marker (see `pleochroma-formats`'s README on `mark_reconstructed`). Exported filenames are
sanitized (`\ / : * ? " < > |` stripped) and offered as the default name in a
native Save As dialog. Cancelling that dialog writes nothing at all — an export
the user declined to name is not quietly written somewhere else.

**Export Gem Cut Studio File**, next to it in the detail header (Advanced interface
only), writes the library's cutting instructions as a Gem Cut Studio `.gcs` file.
A design with concave tiers is first asked about with the "Export
Anyway" question (manual Chapter 16).

**Choosing paths.** Paths are picked in native OS dialogs (`rfd`).

- A single file asks with a Save dialog each time. It opens in the export folder that was chosen
  for pictures, or, when none was chosen, in the folder `exports` below the folder the program
  was started from, if there is one. The dialog for a `.psdd` file prefers the folder the design
  came from; the dialogs for cutting sheets and diagrams leave the folder to the system.
- Pictures and tilt videos go into the export folder (`export_directory`). When none is set,
  "Choose an Export Folder" asks once. **Change...** in the export dialog picks another one and
  starts in the present one. The folder cannot be typed.
- **Choose...** for the HDR map loads the picked file at once and starts in the folder of the
  present map.
- **Browse...** for the certificate folder fills the field beside it, and a pasted path works too.
- Import has no field, because choosing is the action.
- Closing a dialog without a choice changes nothing.

## High-Resolution Still Export

Independent of the live view and of the `.asc` export above: renders the current
scene at its own resolution and sample count on its own worker thread, so a
multi-minute 4K render neither blocks nor corrupts the live view's
accumulation. Output is PNG, at 1080p, 4K, or a custom size (16..8192 px per
side), at 8..32768 samples per pixel for the Path-Traced engine (a slider in powers of
two, 2^3 to 2^15; the Ray-Traced engine takes 1, 4, 8 or 16 anti-aliasing taps instead), in sRGB, Display P3, or Rec.2020 — the two
wide-gamut spaces get a generated ICC profile embedded so the file is never
silently misread as sRGB.

**Live preview.** While the export runs, the dialog shows a preview of the
render in progress, refreshed about twice a second alongside the progress bar.
It is box-downsampled straight from the live accumulation buffers (both of them,
on a hybrid CPU+GPU export) and normalized by the samples actually completed, so
it looks correct from the first tick rather than dark until the end. It is
always tone-mapped through the sRGB path regardless of the export's chosen color
space, because it is displayed on screen by a widget that cannot carry an ICC
profile — the preview is a guide to composition and convergence, not a proof of
the final file's color.

### Remote Compute: Timeouts and Liveness

The export dialog's compute choices are **Local Only**, **Remote Only** and
**Local + Remote**. A remote chunk dispatch (calibration or a share of the main render) is judged
against the same two-tier liveness deadline the live view's connection
uses (see [remote-rendering.md](remote-rendering.md)'s own "Timeouts and
Liveness" section): a generous 30s first-event grace for the wait for that
chunk's very first update (a worker's calibration/warm-up at a high resolution
with a coarse cadence can legitimately take that long), then a tighter 8s
steady-state deadline once at least one update has arrived. Bytes of a picture that
arrive, or of this computer's share that leave, count as a sign of life. This avoids
reporting a worker as silent while its first calibration tick is still computing.

When a chunk's dispatch does time out (or fails for any other reason) partway
through, the export does not silently finish without that chunk's remaining
samples: with a local fallback available (**Local + Remote**), the unfinished
remainder is handed to the local CPU lane, a toast names how long the
worker was silent, and remote keeps trying fresh chunks (a fresh connection
each time) for whatever of the export's sample budget is still unclaimed —
after two failures in a row it gets a pause of 15 to 120 seconds before the
next chunk. With **Remote Only** the lane sends the missing samples again, at
once and then after pauses of 15, 30 and 60 seconds; the fifth failure in a
row fails the export with the reason.

All of the above is the dialog's default **Transfer: Full Data** path. **Final
Picture Only** instead sends one `FinalImageRequest` for the whole image and writes
the finished PNG the remote returns. Local lanes are not idle by default, though:
with **Local + Remote**, the `contribute_to_final_picture` setting (default on,
Render tab: "Final-Picture Exports: This Machine Renders a Share Too") traces
a share of the samples locally and uploads it as one `CONTRIBUTION`, which the
coordinator folds in before tone-mapping; turn the setting off to leave this
machine idle during the export instead. See
[remote-rendering.md](remote-rendering.md)'s "Transfer: Full Data or Final Picture" section for its fallbacks. A
scene lit by an HDR map is only sent to a remote that advertises HDR support; any
other remote leaves that export local-only, with a note, so the whole image is lit by
one environment.
