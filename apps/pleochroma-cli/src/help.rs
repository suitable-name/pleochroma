//! The help pages: [`text`] returns the page for a [`Topic`].
//!
//! The pages are plain strings so a test can check that every flag the parser takes is on its
//! page, and the README can quote them.

use crate::args::Topic;
use pages_jobs::{IMAGE_COMPARE, RENDER, SAPPHIRE, TILT_VIDEO};
use pages_metrics::METRICS;

mod calibrate;
mod pages_jobs;
mod pages_metrics;
#[cfg(test)]
mod tests;

const ROOT: &str = "\
pleochroma-cli: solve, check, optimize, retarget, sweep and export faceting designs without a window.

Usage:
  pleochroma-cli <command> <design>... [options]
  pleochroma-cli <command> --help

A <design> is a .psdd, .asc, .gem or .gcs file. Every command that
takes a design takes several (the shell expands globs as usual): see Several designs below.

Commands:
  info      Name, gear, symmetry, tier list and material of a design.
  materials  Optics and gem data of the built-in materials: the table, or one material.
  solve     Solve the design, report closure and warnings, optionally save it.
  metrics   Windowing, brilliance, extinction, fire and the proportions of the stone.
  validate  Manufacturability warnings and the overall Good / Check / Problem verdict.
  optimize  Search for better facet angles and optionally save the best result.
  explore   Look for different, cuttable ways to continue a design (Design Paths).
  retarget  Adapt the angles to another material with the dialog's validity gate.
  sweep     Score one tier over a range of angles.
  snap-meets  Move tiers that reach no meet point onto the nearest point on the stone.
  export    Write .asc, .psdd, .gcs or the cutting sheet (.html or .pdf).
  census    Measure the meet-preserving gate over templates, files and a library (read-only).
  render      Render a still picture from a render job file (*.job.json).
  tilt-video  Render a tilt video from a render job file; resumes from its frames.
  image-compare  Compare two PLRAW1 renders as a viewer sees them (render-acceleration benchmark).
  sapphire  Growth chemistry of a lab-grown sapphire: Fermi level, charge states, crystal check, color.

render and tilt-video take a job file instead of a design: pleochroma-cli render --help.
sapphire takes dopants instead of a design: pleochroma-cli sapphire --help.
explore takes one design, not several: pleochroma-cli explore --help.

Options for every command:
  -h, --help     Show the page of a command (pleochroma-cli retarget --help).
  -V, --version  Show the version.
  --licenses     Show the license of this program and of the Noto Sans font it draws text with.
  --no-update-check
                 Do not ask GitHub for a newer release. Without it, a newer release
                 is named in one info line on standard error (never on standard output);
                 the variable PLEOCHROMA_NO_UPDATE_CHECK (any value) does the same.
  --radv-workaround on|off
                 GPU builds on Linux: work around Mesa's RADV driver, which renders some
                 zoned stones (opal) and stones with oriented inclusions wrong (sets
                 ACO_DEBUG=nosched, about 10 % slower GPU). Default: on only with an AMD
                 GPU on the amdgpu kernel driver;
                 the variable PLEOCHROMA_RADV_WORKAROUND (on or off) does the same.

Material and lighting:
  --material NAME   A built-in material, or a custom one of the --db library.
  --ri N            A bare refractive index instead (a flat, non-dispersive material).
  --db FILE         A design library (facet_diagrams.sqlite), opened read-only, for its
                    custom materials.
  --lighting NAME   metrics only: a second light to see the figures in (no rating follows it):
                    daylight, incandescent, ring, spotlight, iso (or grading: the grading
                    tray, the default), tent, dome (sky, no sun), sun (sky plus direct sun),
                    tray (white tray), shop, window, illuminant-a or aset.

Several designs:
  pleochroma-cli metrics *.psdd --csv
  Each design runs as the command would run on it alone, in the order given.
  - Text reports follow one another, each under a \"==> FILE <==\" line and a blank line between.
    JSON reports follow one another as complete documents. metrics --csv prints its header
    line once and a row for each design.
  - --out FILE (for sweep, --csv FILE) names one file, so it is refused with several designs.
    --out-dir DIR writes one file for each design instead, named after the design without its
    extension: DIR/<name>.<extension of that output> (.psdd for solve, optimize, retarget and
    snap-meets; .txt, .json or .csv for a report; the chosen format for export, which then needs
    --format). DIR must exist.
    Two designs that would get the same file name are refused before anything runs.
  - A design that fails prints its error under its name and the others still run. The exit code
    is the first failure's code (else 4 when a validate verdict is Problem or a snap-meets run
    left something to look at, else 0), and the files of the designs that worked are written.
    The last line says how many failed.

Exit codes:
  0  Done.
  1  The command line is wrong.
  2  The design cannot be used, or a result was refused (nothing is written then).
  3  A file could not be read or written.
  4  validate: the verdict is Problem. snap-meets: a tier still has no meet point, or the
     snap cut facets away (the snapped design is written all the same).
  5  render and tilt-video only: the render failed or was stopped.

Output is deterministic: fixed decimals, stable order, JSON with sorted keys. (render and
tilt-video print their progress and an estimate of the time left to standard error.)

Angles: the text reports show every facet angle as a positive number, and the block
(crown, pavilion, girdle) says which side of the girdle it is on. JSON keeps the stored
signed convention instead, the one the design files use: a pavilion angle is negative.
";

const INFO: &str = "\
Usage: pleochroma-cli info <design>... [--json] [--out FILE | --out-dir DIR] [--db FILE]

Prints the design's name, gear, symmetry, preform (shape, size and offset), material and the
tier list (standard code, the tier's own name, block, angle as a positive number, index
positions, what each tier meets or follows). Does not solve.

Under the Material line the Gem Data of the material follow: hardness, toughness, cleavage,
parting and fracture on one line, then the specific gravity, the care notes and the sources
(short citations; values are typical for the species). A field no gemological source gives
reads \"not recorded\" (toughness: \"not graded\"). With --json, material.gem_data holds every
field, the figures behind them, and each source with its full citation and its address.

  --json       Print JSON instead of text.
  --out FILE   Write the report to FILE instead of printing it.
  --out-dir DIR
               With several designs: write each report to DIR/<name>.txt (.json with --json).
  --db FILE    A design library, for custom materials.
";

const MATERIALS: &str = "\
Usage: pleochroma-cli materials [NAME] [--json | --csv | --markdown TABLE] [--sort COLUMN]
                                [--desc] [--filter KIND] [--dispersion bg|fc] [--bands]
                                [--curves FILE.csv] [--out FILE] [--db FILE]

Without NAME: the Material Reference table of every built-in material (and the custom materials
of --db), in catalog order: crystal system, optic character, refractive index (n_D),
birefringence, dispersion, specific gravity, Mohs hardness, toughness and cleavage. A dash
means the value is not recorded. Values are typical for each species.

With NAME (any letter case; several words need no quotes): the details of that material:
optics (n_D, principal indices, birefringence, dispersion in both conventions, Abbe number,
critical angle) with the sources of the curves and the spectrum, its colors as hex per
direction in daylight and under a 3200 K lamp, its color variants, effects, the gem data and
the weight against diamond.

  --json       JSON instead of text, with the full citation and the address of every source.
  --csv        The table as CSV (the table only).
  --markdown TABLE
               One of the manual's tables as Markdown (the table only): optics (Appendix C,
               with the Abbe number), gem-data (Appendix C), built-in (the materials chapter)
               or sources (every source with its address, and the notes where sources differ).
  --sort COLUMN
               Order the table by name, system, optic, ri, birefringence, dispersion, sg,
               hardness, toughness or cleavage. Missing values come last.
  --desc       Largest first (hardest, highest index, ...).
  --filter KIND
               natural, synthetic, glass, custom (the --db library's own materials) or all.
  --dispersion bg|fc
               The dispersion shown: bg (default), n at 430.8 nm minus n at 686.7 nm, the
               figure gem references print; or fc, n at 486.1 nm minus n at 656.3 nm, the
               figure the Material Editor takes. Both come from the material's index curve.
  --bands      With NAME: list the absorption bands of every ray (center, width, peak).
  --curves FILE.csv
               With NAME: write wavelength and the refractive index of every direction
               (380 to 750 nm, every 5 nm) to FILE.csv.
  --out FILE   Write the report to FILE instead of printing it.
  --db FILE    A design library, for custom materials.
";

const SOLVE: &str = "\
Usage: pleochroma-cli solve <design>... [--out FILE.psdd | --out-dir DIR] [--json] [--db FILE]

Solves every tier, checks that the facets enclose a stone and lists the manufacturability
warnings. Exit code 2 when the design does not solve or does not close.

  --out FILE   Save the design as a .psdd file (also converts .asc, .gem and .gcs).
               Nothing is written when the design does not solve and close.
  --out-dir DIR
               With several designs: save each as DIR/<name>.psdd.
  --json       Print JSON instead of text.
  --db FILE    A design library, for custom materials.
";

const VALIDATE: &str = "\
Usage: pleochroma-cli validate <design>... [--json] [--material NAME | --ri N]
                               [--out FILE | --out-dir DIR] [--db FILE]

Lists the manufacturability warnings and the overall verdict of the desktop editor's status
strip: Good, Check or Problem, with the reasons. Exit code 4 when the verdict is Problem,
2 when the design cannot be read. With several designs the exit code is 4 when none failed
and at least one is a Problem.

  --json            Print JSON instead of text.
  --material NAME   Judge the optics in this material instead of the design's own.
  --ri N            Judge the optics in a material of this refractive index.
  --out FILE        Write the report to FILE instead of printing it.
  --out-dir DIR     With several designs: write each report to DIR/<name>.txt (.json).

The optics are always measured under the grading tray, as the editor's status strip does.
  --db FILE         A design library, for custom materials.
";

const OPTIMIZE: &str = "\
Usage: pleochroma-cli optimize <design>... [--preset NAME] [--budget N] [--starts N] [--seed N]
                               [--vary-anchored] [--candidates N]
                               [--keep-look [--share-tolerance X] [--share-floor X]
                                [--share-view top|true] [--row-search] [--row-share X]]
                               [--json] [--out FILE.psdd | --out-dir DIR] [--db FILE]

Runs the Optimize tab's search on the design's own material and lists the ranked candidates.
The best one is saved with --out. When the search finds nothing better, nothing is written.
Without --keep-look the table also says whether each candidate keeps the design's look.

  --preset NAME      balanced (default), brilliance, low-windowing, low-extinction,
                     keep-weight, lighten-dark or intensify-pale. The last two also steer the
                     face-up tone (lighter, or a stronger color) of a colored material,
                     sized by the design's girdle width.
  --budget N         Evaluations of the coordinate stage (default 800), shared by all starts.
  --starts N         Starting arrangements to try, 1 to 32 (default 8). Each start gets at least
                     four sweeps of the free tiers; a budget too small for that runs fewer
                     starts, and --starts 1 is the plain single descent.
  --seed N           The search seed (default 0). The same inputs give the same result.
  --vary-anchored    Turn pinned (scale-reference) tiers about their girdle edges too. On by
                     default when every tier is pinned, as in the tab. The table and the
                     culet are never turned; with this on, their depth can follow the
                     meets. The girdle stays.
  --candidates N     How many ranked candidates to keep, 1 to 5 (default 3).
  --keep-look        Keep the design's look: fine-tune angles only (each facet's share within a
                     fifth, rows in order, tight proportions). Off by default here, as in
                     Advanced.
  --share-tolerance X  Tuning: how much of itself a facet's share may change, above 0 and at
                     most 1 (default 0.2). Needs --keep-look.
  --share-floor X    Tuning: the share allowance as a fraction of the zone, 0 to 0.1 (default
                     0.002), so a very small facet may still move. Needs --keep-look.
  --share-view top|true  Tuning: measure shares in the top view (default) or by true facet
                     area. Needs --keep-look.
  --row-search       Tuning: try coordinated row moves first (every tier of a row steeper or
                     shallower together), then fine-tune from there and from the design
                     itself. Takes two to three times as long. Needs --keep-look.
  --row-share X      Tuning: turn the row search on and set the part of the budget it may
                     spend, 0 to 0.5 (default 0.15). Needs --keep-look.
  --json             Print JSON instead of text.
  --out FILE         Save the best candidate as a .psdd file.
  --out-dir DIR      With several designs: save each best candidate as DIR/<name>.psdd.
  --db FILE          A design library, for custom materials.

The search scores and tones under the grading tray, as the tab does: there is no --lighting.
";

const EXPLORE: &str = "\
Usage: pleochroma-cli explore <design> [--material NAME | --ri N]
                              [--budget quick|standard|thorough] [--steps N]
                              [--rate-tilt 30|90] [--paths N] [--seed N] [--moves LIST]
                              [--block pavilion|crown]
                              [--keep-outline yes|no] [--keep-meets yes|no]
                              [--add-facets yes|no] [--remove-merge yes|no]
                              [--table-crown yes|no]
                              [--json | --csv] [--out FILE] [--write-designs DIR]
                              [--quiet] [--db FILE]

Design Paths from a script: looks for different, cuttable ways to continue a design, as the Paths
mode of the editor does, and prints what it found. Optimize only turns facet angles; this adds,
splits, merges and removes tiers, changes the table and the crown and turns index sets, and keeps
only what a cutter can still cut: a closed stone, a level girdle, no new tier without a meet point,
no facet too small to polish. The design is never changed: a path is a report, and --write-designs
writes each one as a new .psdd file for inspection (never over the input).

The report starts with the design's figures and the weaknesses found in it, then lists the paths:
for each the move type and its parameters, the weakness it addresses, every figure with its change
against your design, the cuttability badges (Meet-point appears only when no tier lacks a meet
point), the utility and the costs. It ends with what was tried: for each move type the designs
tried and why they were dropped. Everything is scored on this computer under the grading tray, so
there is no --lighting. explore takes one design.

  --material NAME   Score in this material instead of the design's own.
  --ri N            Score in a material of this refractive index.
  --budget SIZE     quick, standard (default) or thorough: how many designs are tried and how far
                    each is refined. Quick tries at most six move types and does not refine.
                    Quick makes one move per path, standard up to three and thorough up to five.
  --steps N         The most moves one path holds, 1 to 5 (default: the run size's own). Each
                    step carries the best designs of the step before on and tries moves on them.
                    The JSON lists every step of a path in steps, and the progress lines name
                    the step.
  --rate-tilt DEG  The range the tilt is rated over, 30 (default) or 90 degrees from table up.
                    The tilt rows are headed \"Rated tilt, to ±30°\" (or ±90°), and the JSON and
                    the CSV carry tilt_rating_range_deg. There is no --tilt-range: the displayed
                    tilt average of a path is metrics --tilt --tilt-range DEG on the design
                    --write-designs wrote.
  --paths N         The most paths to return, 1 to 10 (default 8).
  --seed N          The run seed (default 0). The same inputs give the same result.
  --moves LIST      Only these move types, separated by commas: culet, split, table, star,
                    crown, pavilion, break, girdle, merge, remove, pair or turn. M1 to M12 name
                    them in that order too. --families is the same flag.
  --block NAME      Only the pavilion or only the crown.
  --keep-outline yes|no
                    Keep the girdle outline (default yes). With no, girdle facets (girdle) are
                    tried too and a path may change the outline; it is badged Outline changed.
  --keep-meets yes|no
                    Refuse a design with more tiers without a meet point than yours (default yes).
  --add-facets yes|no
                    May add facets: culet, split, star and break (default yes).
  --remove-merge yes|no
                    May merge or remove tiers: merge and remove (default yes).
  --table-crown yes|no
                    May change the table: table (default yes).
  --json | --csv    JSON with sorted keys, or a header line, a row for your design and a row for
                    each path. Both carry model_version, pattern_model_version and
                    tilt_rating_range_deg.
  --out FILE        Write the report to FILE instead of printing it.
  --write-designs DIR
                    Write each path as DIR/<design>_path<NN>_<move>.psdd. DIR must exist.
  --quiet           Print no progress lines on standard error.
  --db FILE         A design library, for custom materials.
";

const RETARGET: &str = "\
Usage: pleochroma-cli retarget <design>... (--material NAME | --ri N) [--mode shift|optimize]
                               [--crown-follow | --crown-fraction F | --crown-ratio]
                               [--preset NAME]
                               [--range DEG] [--budget N] [--seed N] [--no-keep-look]
                               [--girdle-allowance]
                               [--json] [--out FILE.psdd | --out-dir DIR] [--db FILE]

Adapts the facet angles to another material with the Retarget dialog's engine and validity
gate: every facet turns about its girdle corners, and the result is checked for a closed
stone, a girdle that survives, a table that stays flat and facets that do not vanish.
A result the gate refuses is never written: the reasons are printed and the exit code is 2.
Only a Valid verdict applies, as in the dialog's Apply: a change that could not be checked (the
current design does not solve or close) is refused with the same verdict line, so there is no
option to let one through. The design's material is set to the target in the saved file.

  --material NAME      The material to retarget for.
  --ri N               A bare refractive index instead.
  --mode shift         The Shift only (default): the pavilion gets just steep enough to stay
                       safe in the material (2 degrees over its critical angle, or the margin a
                       facet has if that is less), and the crown follows. A material with a
                       higher index needs no angle to move, so the material alone changes.
  --mode optimize      The Shift, then a search around it for better angles.
  --crown-follow       Scale every crown angle's tangent by the pavilion's vertical stretch, so
                       the stone keeps its silhouette and table size (default: the crown
                       follows the pavilion's stretch).
  --crown-fraction F   Move the crown by this share (0 to 1) of the pavilion's shift
                       instead (0 leaves the crown where it is).
  --crown-ratio        Scale the crown angle by the ratio of the two critical angles instead.
  --preset NAME        What the search favors (optimize mode; default balanced).
  --range DEG          Degrees either side of each angle the search may move (default 6).
  --budget N           Evaluations of the search (default 300).
  --seed N             The search seed (default 0).
  --no-keep-look       Do not hold the search to the design's look (optimize mode). By default
                       it only accepts stones in which every facet row keeps its share of the
                       crown, pavilion or girdle within a fifth and the rows keep their order,
                       and scores every option with a penalty for drifting from the design's
                       table size and crown-to-pavilion ratio. When the Shift result itself
                       changes the look and the search finds no stone that keeps it, it starts
                       again from the largest part of the Shift change that keeps the look;
                       when no valid option keeps the look even then, it runs without the
                       first limit and says so.
  --girdle-allowance   Allow a thicker girdle, as the dialog's \"Allow a Thicker Girdle (up to
                       +10 %)\": when the new angles would pinch the girdle at its corners, thicken
                       the band by 5 % and then 10 % (never thinner) before giving up. Plan view,
                       table and culet size and the crown-to-pavilion ratio are kept exactly; the
                       result text says which step was used. On in the dialog; off here unless
                       given, so a result that is refused without it may be valid with it.
  --json               Print JSON instead of text.
  --out FILE           Save the retargeted design as a .psdd file.
  --out-dir DIR        With several designs: save each as DIR/<name>.psdd.
  --db FILE            A design library, for custom materials.

The optical figures are always scored under the grading tray, as the dialog scores them:
there is no --lighting.
";

const SWEEP: &str = "\
Usage: pleochroma-cli sweep <design>... --tier NAME --from A --to B --step S [--tilt]
                            [--csv FILE | --out-dir DIR] [--json] [--material NAME | --ri N]
                            [--db FILE]

Sets one tier to every angle from A to B in steps of S, solves and scores each one, and
prints the table, from the flattest angle to the steepest. The design's own angle is always
a row. Angles are positive numbers, and the side of the girdle comes from the tier:
--from 39 --to 43 --step 0.5 sweeps a pavilion tier. A sign in front is ignored, so
--from -43 --to -39 does the same. The text table and the CSV show positive angles; the
JSON keeps the stored signed ones (a pavilion angle is negative).

  --tier NAME       The tier: its name (P1, G1/G2), or #N for the Nth row of the tier list.
  --from A --to B   The range in degrees from flat, either end first.
  --step S          The distance between angles; at most 200 angles in all.
  --tilt            Also average the tilt performance of every row. One full sweep took
                    about 29.5 s on the 16-thread Linux reference system. A row traced
                    on one thread takes longer.
  --csv FILE        Write the rows as CSV to FILE.
  --out-dir DIR     With several designs: write each one's rows to DIR/<name>.csv.
  --json            Print JSON instead of text.
  --material NAME   Score in this material instead of the design's own.
  --ri N            Score in a material of this refractive index.
  --db FILE         A design library, for custom materials.

Every row is scored under the grading tray, as the editor's sweep does: there is no --lighting.
";

const SNAP_MEETS: &str = "\
Usage: pleochroma-cli snap-meets <design>... (--out FILE.psdd | --out-dir DIR | --dry-run)
                                 [--max-move MM | --max-move-fraction F] [--db FILE]

Moves the depth of every tier that reaches no meet point onto the nearest point already on
the stone, so the cutter has a point to cut it to. The cutting sheet's meet column names the
point a tier's facets reach at the moment the tier is cut, on the stone cut so far. A tier set
to a free depth (by Optimize, or by hand) often reaches none, and the sheet then gives only
its depth (\"Cut to depth 2.81 mm.\"). This command walks the cutting order and gives each
such tier that is set by an explicit depth the depth that puts it through the nearest point
of the stone cut so far, when that point is within the limit. The anchors (the tiers that set
the stone size, the centerpoint, the girdle width or the girdle line) never move, and no angle
or index changes. The design is then solved again and its meet points worked out once more.

It prints one line for each tier it moved, the facets the new depths cut away, then the tiers
that still have no meet point:
  P2  0.7662 -> 0.7598  (moved 0.03 mm, now meets P1, G1)
  Cut away by the snap: P3 (all 10 facets) and C3 (3 of 10 facets)
  Still no meet point: T (0.83 mm off)
Distances are in millimeters when the design has a girdle width, else a share of the
stone's size (1.2 % of the stone's size).

The nearest point can be another point than the designer meant, and the new depths can cut
small tiers away: moving a depth changes the design. The snapped stone is checked by the same
rule as the editor's Snap to Meets fix. The snap is refused (exit code 2, nothing is written)
when the stone would no longer solve or close, would lose its girdle or get a much thinner
one, or would put the table or the culet on the wrong side of the girdle. Facets that are cut
away do not refuse it; they are listed. Check the optics afterwards (pleochroma-cli metrics,
validate).

  --out FILE           Save the snapped design as a .psdd file (also converts .asc, .gem and
                       .gcs). Tiers that still have no meet point do not stop the save.
  --out-dir DIR        With several designs: save each as DIR/<name>.psdd.
  --dry-run            Only report what would move. Nothing is written, even with --out.
  --max-move MM        Move a tier at most this many millimeters. Needs the design's girdle
                       width; a design without one refuses it: use
                       --max-move-fraction instead.
  --max-move-fraction F
                       Move a tier at most this share of the stone's size (default 0.02, that
                       is 0.2 mm on a 10 mm stone).
  --db FILE            A design library, for custom materials.

Exit codes: 0 every tier but the anchors meets a point and nothing was cut away;
4 some tier still has no meet point, or the snap cut facets away (the snapped design is
still written); 1 the command line is wrong, or --max-move is given for a design without a
girdle width; 2 the design does not solve or close, before or after the snap, or the snap
would break the stone (nothing is written); 3 a file could not be read or written.
";

const EXPORT: &str = "\
Usage: pleochroma-cli export <design>... --format asc|psdd|gcs|html|pdf
                             (--out FILE | --out-dir DIR) [--db FILE] [--date TEXT]

Writes the solved design in another form. The format may be left out when FILE ends in
.asc, .psdd, .gcs, .html or .pdf. The design must solve and close; nothing is written
otherwise.

  --format asc         GemCAD cutting instructions, the file the editor's Export writes
                       (CRLF line ends).
  --format psdd        A self-contained .psdd design file (the older name pleochroma is
                       accepted too).
  --format gcs         A Gem Cut Studio file, written to the published Gem Cut Studio 1.1
                       file description. Frosted tiers and facets are kept; a concave tier
                       is written as footnotes only.
  --format html        The cutting instructions as a web page in the standard template,
                       headed by the design's title, designer and notes, followed by
                       shaded renderings, the masts and the carat estimate.
  --format pdf         The same cutting instructions as a PDF: the standard template on
                       US Letter pages, the views as line drawings.
  --out FILE           Where to write it.
  --out-dir DIR        With several designs: write each as DIR/<name>.<extension of the
                       format>. --format is then required.
  --db FILE            A design library, for custom materials.
  --date TEXT          The date the html or pdf sheet prints beside the designer, for
                       example 'October 2026'. Without it no date is printed, so the sheet
                       is the same every time.
";

const CENSUS: &str = "Usage: pleochroma-cli census [DESIGN...] [--templates] [--fixtures]
                             [--db FILE (--all | --ids LIST) [--limit N] [--offset M]]
                             [--targets LIST] [--modes shift[,optimize]]
                             [--crown follow|fixed|ratio|fraction=F] [--budget N] [--timings]
                             [--identify-ppm N] [--shift-part F] [--out FILE] [--out-dir DIR]
                             [--json]

Measures what the meet-preserving gate does to many designs and writes one row for each
design, target material and mode: the verdict under the Retarget bounds, the raw shape changes
under bounds no stone reaches, the travel the turn is granted, and for a refused shift whether
the refusal is a branch mismatch (the ideal masts reproduce the meets, the authored constraints
pick another vertex) or a real infeasibility. A Valid row also says how its result keeps the
look of the design it started from (the look_ columns: each facet row's share of its zone
within a fifth, the rows in order of steepness). It changes no design and no library: the
library is opened read-only. A design that cannot be read or captured is a row, never an error.

  DESIGN...         Design files to measure.
  --templates       The nine built-in templates.
  --fixtures        The concave fixture and the 1.72 brilliant.
  --db FILE         A design library (facet_diagrams.sqlite), opened read-only.
  --all             Every design of the library, in ascending entry id order.
  --ids LIST        Only these entry ids (comma separated).
  --limit N         At most N library designs, after --offset (for sharding a long run).
  --offset M        Skip the first M library designs.
  --targets LIST    Materials to retarget to (default diamond,sapphire,quartz,cz,tourmaline;
                    cz is Cubic Zirconia; a number is a bare refractive index). A target within
                    0.005 of a design's own index gets no row.
  --modes LIST      shift (default), optimize or both.
  --crown RULE      follow (default), fixed, ratio or fraction=F, as retarget.
  --budget N        Evaluations of the optimize mode (default 100).
  --timings         Add the timing columns; they differ from run to run, the rest does not.
  --identify-ppm N  An experiment of the shift mode: read planes within N millionths of the
                    stone of one point as one meet, instead of the product's 300 (10 to 5000).
                    It shows how the verdicts move with the length of edge that counts as a meet.
  --shift-part F    An experiment: move the pavilion by the part F of the whole change of the
                    critical angle (more than 0, at most 1; 1 is the whole change) instead of
                    the part the Shift's rule gives, which is only as far as safety asks. A
                    search starts from that stone. It shows how the verdicts and the brilliance
                    move with the size of the Shift.
  --out FILE        Write the report (CSV, or JSON with --json) to FILE; the percentile summary
                    is printed. Without it the report is printed.
  --out-dir DIR     Write the retargeted .psdd of every Valid row to DIR/<key>__<target>__<mode>.psdd
                    (DIR must exist).
  --json            JSON instead of CSV.

The CSV starts with a comment line carrying census_version, and ends with comment lines (#)
holding the percentile tables and the look table. A whole library at five targets takes
hours: start with --targets sapphire --limit 200. Exit code 0 when the census ran.
";

#[cfg(feature = "adaptive-sampling")]
const VERBOSE: &str =
    "  --verbose               Also print the renderer's debug log lines to standard error. The
                          RUST_LOG variable sets the filter; default: warnings, the GPU's
                          decline reasons, the adaptive passes and the CPU+GPU split of every
                          batch.
";
#[cfg(not(feature = "adaptive-sampling"))]
const VERBOSE: &str =
    "  --verbose               Also print the renderer's debug log lines to standard error. The
                          RUST_LOG variable sets the filter; default: warnings, the GPU's
                          decline reasons and the CPU+GPU split of every batch.
";

#[cfg(feature = "adaptive-sampling")]
const ADAPTIVE_USAGE_RENDER: &str =
    "                             [--adaptive] [--target-noise X] [--min-spp N]
                             [--noise-metric relative|absolute] [--gpu-convergence]
";
#[cfg(not(feature = "adaptive-sampling"))]
const ADAPTIVE_USAGE_RENDER: &str = "";

#[cfg(feature = "adaptive-sampling")]
const ADAPTIVE_USAGE_TILT: &str =
    "                                  [--adaptive] [--target-noise X] [--min-spp N]
                                  [--noise-metric relative|absolute] [--gpu-convergence]
";
#[cfg(not(feature = "adaptive-sampling"))]
const ADAPTIVE_USAGE_TILT: &str = "";

#[cfg(feature = "adaptive-sampling")]
const ADAPTIVE_FLAGS_RENDER: &str =
    "  --adaptive              Stop sampling the parts of the picture that have converged: the
                          samples per pixel become a cap, and each 16 x 16 pixel tile stops once
                          it is clean enough (never before --min-spp). Fewer samples for the
                          same picture. Only for the Path-Traced renderer (not with --engine
                          ray). With --compute both or remote a coordinator that has adaptive
                          sampling takes a share of the tiles. A note says how many samples were
                          saved. With --raw-out the counts of the PLRAW1 file are the real ones
                          per pixel; --progress-raw snapshots follow the passes.
  --target-noise X        The noise at which a tile stops; implies --adaptive. With the relative
                          metric a fraction below 1 (default 0.01, one percent of the tile's
                          lightness); with the absolute one a Delta E (default 1).
  --min-spp N             No tile stops before N samples per pixel; implies --adaptive. A multiple
                          of 16 (the pass size), at most the samples per pixel. Default 64 (512
                          when the run renders with branching), or the largest multiple of 16
                          below the samples per pixel if that is less.
  --noise-metric M        How the target is measured: relative|absolute; implies --adaptive.
                          Default relative.
  --gpu-convergence       With --adaptive: keep the picture's sums on the graphics card and
                          measure the tiles there, reading back one value per tile per pass
                          instead of the whole picture. Only when every pass runs on this
                          computer's GPU (not with a coordinator, --local cpu,
                          --progress-raw or --persist-cache); otherwise a note says it was not
                          used and the standard adaptive path renders. Does not turn --adaptive
                          on.
";
#[cfg(not(feature = "adaptive-sampling"))]
const ADAPTIVE_FLAGS_RENDER: &str = "";

#[cfg(feature = "adaptive-sampling")]
const ADAPTIVE_FLAGS_TILT: &str =
    "  --adaptive              Stop sampling the parts of each frame that have converged: the
                          samples per pixel become a cap, and each 16 x 16 pixel tile stops once
                          it is clean enough (never before --min-spp). Every frame runs it on its
                          own. Only for the Path-Traced renderer (not with --engine ray). With
                          --compute both or remote a coordinator that has adaptive sampling takes
                          a share of the tiles. A note per frame says how many samples were saved.
                          Each setting makes a different video: give it its own --out-dir. With
                          --raw-out the counts of the PLRAW1 files are the real ones per pixel.
  --target-noise X        The noise at which a tile stops; implies --adaptive. With the relative
                          metric a fraction below 1 (default 0.01, one percent of the tile's
                          lightness); with the absolute one a Delta E (default 1).
  --min-spp N             No tile stops before N samples per pixel; implies --adaptive. A multiple
                          of 16 (the pass size), at most the samples per pixel. Default 64 (512
                          when the run renders with branching), or the largest multiple of 16
                          below the samples per pixel if that is less.
  --noise-metric M        How the target is measured: relative|absolute; implies --adaptive.
                          Default relative.
  --gpu-convergence       With --adaptive: keep each frame's sums on the graphics card and
                          measure the tiles there, reading back one value per tile per pass
                          instead of the whole frame. Only when every pass runs on this
                          computer's GPU (not with a coordinator, --local cpu or
                          --persist-cache); otherwise a note says it was not used and the
                          standard adaptive path renders the frame. Does not turn --adaptive on
                          and does not change the frame folder.
";
#[cfg(not(feature = "adaptive-sampling"))]
const ADAPTIVE_FLAGS_TILT: &str = "";

/// The part of the `render` and `tilt-video` pages whose text depends on the build: the
/// `(marker line, text)` replaces the marker's line in the page (the `--verbose` entry names the
/// adaptive passes only in a build that has them).
const VERBOSE_PARTS: [(&str, &str); 1] = [("@VERBOSE@\n", VERBOSE)];

/// The parts of the `render` and `tilt-video` pages that differ with the `adaptive-sampling`
/// feature: each `(marker line, text)` replaces the marker's line in the page. With the feature
/// the texts are the adaptive sampling flags and the usage lines that name them; without it the
/// flags do not exist, so every entry is empty.
const ADAPTIVE_PARTS: [(&str, &str); 4] = [
    ("@ADAPTIVE_USAGE_RENDER@\n", ADAPTIVE_USAGE_RENDER),
    ("@ADAPTIVE_USAGE_TILT@\n", ADAPTIVE_USAGE_TILT),
    ("@ADAPTIVE_FLAGS_RENDER@\n", ADAPTIVE_FLAGS_RENDER),
    ("@ADAPTIVE_FLAGS_TILT@\n", ADAPTIVE_FLAGS_TILT),
];

/// The help page for `topic`.
#[must_use]
pub fn text(topic: Topic) -> String {
    let page = match topic {
        Topic::Root => ROOT,
        Topic::Info => INFO,
        Topic::Materials => MATERIALS,
        Topic::Solve => SOLVE,
        Topic::Metrics => METRICS,
        Topic::Validate => VALIDATE,
        Topic::Optimize => OPTIMIZE,
        Topic::Explore => EXPLORE,
        Topic::Retarget => RETARGET,
        Topic::Sweep => SWEEP,
        Topic::SnapMeets => SNAP_MEETS,
        Topic::Export => EXPORT,
        Topic::Census => CENSUS,
        Topic::Render => RENDER,
        Topic::TiltVideo => TILT_VIDEO,
        Topic::ImageCompare => IMAGE_COMPARE,
        Topic::Sapphire => SAPPHIRE,
        Topic::CalibratePrecision => calibrate::CALIBRATE_PRECISION,
    };
    // The build-dependent parts of the render and tilt-video pages (see `VERBOSE_PARTS` and
    // `ADAPTIVE_PARTS`).
    let page = VERBOSE_PARTS
        .into_iter()
        .chain(ADAPTIVE_PARTS)
        .fold(page.to_string(), |page, (marker, part)| {
            page.replace(marker, part)
        });
    // The UV lamps are offered only in a `physical-color` build, as in the desktop app.
    #[cfg(feature = "physical-color")]
    return page.replace(
        "illuminant-a or aset.",
        "illuminant-a, aset,\n                    uv365 or uv395.",
    );
    #[cfg(not(feature = "physical-color"))]
    page
}
