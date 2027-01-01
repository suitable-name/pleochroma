# pleochroma-cli

The Pleochroma design engines from a script: solve, check, score, optimize, explore, retarget, sweep
and export a faceting design without a window and without a GPU. It runs the same engines as
the desktop editor (`pleochroma-cut-core` and `pleochroma-editor`), so a number printed here
is the number the editor shows.

```
cargo run -p pleochroma-cli -- <command> <design>... [options]
cargo run -p pleochroma-cli -- <command> --help
```

A `<design>` is a `.psdd`, `.asc`, `.gem` or `.gcs` file. The kind is read from the
extension. Every command that takes a design takes several: see [Several designs](#several-designs).

## Commands

| Command | What it does |
|---|---|
| `info` | Name, gear, symmetry, preform (shape, size and offset), material and the tier list; a tier cut to a picked corner ends its meet column with the corner's three facets. Under the material it prints the Gem Data (hardness, toughness, cleavage, fracture, specific gravity, care, sources); see [Materials](#materials). Does not solve. |
| `materials` | The optics and the gem data of the built-in materials: a table of all of them, or the details of one (optics, colors as hex, variants, effects, durability, sources). Also writes the manual's material tables as Markdown. See [Materials](#materials). |
| `solve` | Solves every tier, checks that the facets enclose a stone, lists the manufacturability warnings. `--out` saves the design as `.psdd` (this converts `.asc`, `.gem` and `.gcs`). |
| `metrics` | Table-up windowing, brilliance, extinction, fire, scintillation, Contrast and the zone shares, the proportions and the yield. `--tilt` also averages the tilt performance; `--aset-grid` also prints the grid Contrast is computed from; `--pattern` adds the figures of the face pattern by region. See [Figures of metrics](#figures-of-metrics), [Contrast and the zone shares](#contrast-and-the-zone-shares) and [Pattern figures](#pattern-figures). |
| `validate` | The warnings and the overall Good, Check or Problem verdict of the editor's status strip. |
| `optimize` | The Optimize tab's search on the design's own material. Lists ranked candidates; `--out` saves the best. |
| `explore` | Design Paths: different, cuttable ways to continue a design (tiers added, split, merged or removed, the table and crown, turned index sets), as text, JSON or CSV. Takes one design and changes none. See [Design Paths](#design-paths). |
| `retarget` | The Retarget dialog's engine and validity gate, for another material. |
| `sweep` | Sets one tier to every angle of a range and scores each one. |
| `snap-meets` | Moves the depth of every tier that reaches no meet point onto the nearest point already on the stone, so the cutter has a point to cut it to. See [Snap meets](#snap-meets). |
| `export` | Writes `.asc` (GemCAD cutting instructions), `.psdd`, `.gcs` or the cutting sheet as `.html` or `.pdf` (both in the standard cutting-instructions template; the web page adds shaded renderings, the masts and the carat estimate after it). `--format psdd` also accepts the alias `pleochroma`. |
| `census` | Read-only measurement of the meet-preserving gate over templates, files and a library. See [Census](#census). |
| `render` | Renders a still picture from a render job file (`*.job.json`) made by the desktop app. See [Render jobs](#render-jobs). |
| `tilt-video` | Renders a tilt performance video from a render job file, and resumes from the frames already written. |
| `image-compare` | Compares two `PLRAW1` renders as a viewer sees them (CIEDE2000, glints, samples saved), for the render-acceleration benchmark. See `pleochroma-cli image-compare --help`. |
| `sapphire` | The growth chemistry of a lab-grown sapphire: the Fermi level, the charge state of every dopant, the crystal check and the color. Takes dopants, not a design. See [Sapphire growth chemistry](#sapphire-growth-chemistry). |

### Examples

```
pleochroma-cli info round.asc
pleochroma-cli materials --sort hardness --desc
pleochroma-cli materials Topaz --bands --curves topaz-index.csv
pleochroma-cli materials --markdown gem-data
pleochroma-cli solve round.asc --out round.psdd
pleochroma-cli metrics round.psdd --ri 1.76 --json
pleochroma-cli metrics round.psdd --material Sapphire --tilt --csv
pleochroma-cli metrics round.psdd --ri 1.76 --aset-grid
pleochroma-cli metrics round.psdd --material Sapphire --pattern --csv
pleochroma-cli validate round.asc --json
pleochroma-cli optimize round.psdd --preset brilliance --budget 400 --starts 4 --seed 7 --out better.psdd
pleochroma-cli explore round.psdd --material Sapphire --budget quick
pleochroma-cli explore round.psdd --budget standard --json --out paths.json --write-designs paths
pleochroma-cli retarget round.psdd --material Sapphire --crown-fraction 0.33 --out sapphire.psdd
pleochroma-cli retarget round.psdd --ri 1.7681 --mode optimize --range 4 --out sapphire.psdd
pleochroma-cli sweep round.psdd --tier "Pavilion Main" --from 39 --to 43 --step 0.5 --csv sweep.csv
pleochroma-cli snap-meets better.psdd --dry-run
pleochroma-cli snap-meets better.psdd --max-move 0.15 --out snapped.psdd
pleochroma-cli export round.psdd --format html --out sheet.html
pleochroma-cli export round.psdd --out sheet.pdf
pleochroma-cli export round.psdd --out round.asc
pleochroma-cli metrics *.psdd --csv
pleochroma-cli solve old/*.asc --out-dir converted
pleochroma-cli export *.psdd --format html --out-dir sheets
```

Angles are positive numbers, as the tier table shows them: the side of the girdle comes from
the tier, so a sweep over the pavilion is `--from 39 --to 43` (a sign in front is ignored, so
`--from -43 --to -39` does the same). A tier is named by its name (`P1`, `G1/G2`) or by `#N`,
the Nth row of the tier list.

**Angles in the output.** The text reports (`info`, `sweep`, `optimize`, `retarget`) and the
`sweep` CSV show every facet angle as a positive number, with the block (crown, pavilion,
girdle) naming the side, and `info` lists each tier's standard code (`P1`, `C1`, `Table`)
beside its own name. **`--json` keeps the stored signed convention**, the one the design files
use (GemCAD's format needs it): in JSON a pavilion angle is negative, and every `angle_deg`,
`from_deg`, `to_deg` and `current_deg` is signed. A difference (a change or a margin) is a
difference and keeps its sign in both.

**The gear index offset.** `info` prints the index wheel's offset in teeth and as the angle it
turns the wheel by: `96 teeth, index offset 3 teeth (11.25 degrees)`. The angle is
`360 * offset / teeth`. In `--json` the stored value is `gear_index_offset_teeth` and the angle
is `gear_reference_angle_deg`; a gear with no teeth has no angle, so that key is `null` and the
text line prints the offset alone.

`export --date TEXT` sets the date that the `.html` or `.pdf` cutting sheet prints beside the
designer (for example `--date "October 2026"`). Without it no date is printed, so the sheet is the
same every time.

## Materials

`pleochroma-cli info` prints the Gem Data of the design's material under its `Material` line: the
Mohs hardness, toughness, cleavage and fracture on one line, then the specific gravity with its
range, the care notes and the sources as short citations. A value no gemological source gives
reads `not recorded` (a toughness no source grades reads `not graded`). Values are typical for the
species. With `--json`, `material.gem_data` holds every field: the figures, the notes where
sources differ, the specific gravity with its basis (`cited` or `derived`), and `source_links`,
each source with its full citation and its address.

```
Material:  Topaz (n 1.6272)
  Gem data:  Mohs 8 · toughness poor · cleavage perfect basal {001} · fracture subconchoidal to uneven
  SG:        3.53 (3.49–3.57)
  Care:      The cleavage needs care in cutting, polishing and mounting; ...
  Sources:   GIA, Topaz care guide; GIA, Gem Cleaning and Display Chart (rev. Oct 2018); ...
```

`pleochroma-cli materials [NAME]` reads the same data without a design.

| Form | Prints |
|---|---|
| `materials` | The Material Reference table: crystal system, optic character, n_D, birefringence, dispersion, specific gravity, Mohs hardness, toughness and cleavage of the 40 built-in materials, in catalogue order. |
| `materials NAME` | One material (any letter case; several words need no quotes): optics, the sources of its curves and spectrum, colors as hex per direction in daylight and under a 3200 K lamp, color variants, effects, durability, weight against diamond and sources. |

| Flag | Meaning |
|---|---|
| `--json` | JSON instead of text, with the full citation and address of every source. |
| `--csv` | The table as CSV. |
| `--markdown TABLE` | One of the manual's tables as Markdown: `optics` (dispersion to four places) and `gem-data` (Appendix C), `built-in` (the materials chapter), `sources` (every source with its address, and the notes where sources differ). |
| `--sort COLUMN`, `--desc` | Order the table by `name`, `system`, `optic`, `ri`, `birefringence`, `dispersion`, `sg`, `hardness`, `toughness` or `cleavage`; `--desc` puts the largest first. Missing values come last. |
| `--filter KIND` | `natural`, `synthetic`, `glass`, `custom` (the `--db` library's own materials) or `all`. |
| `--dispersion bg` or `fc` | The dispersion shown: `bg` (default) is n at 430.8 nm minus n at 686.7 nm, the figure gem references print; `fc` is n at 486.1 nm minus n at 656.3 nm, the figure the Material Editor takes. Both come from the material's index curve. |
| `--bands` | With a name: the absorption bands of every ray (centre, width, peak). |
| `--curves FILE.csv` | With a name: the refractive index of every direction against wavelength (380 to 750 nm, every 5 nm). |
| `--out FILE`, `--db FILE` | Write the report to a file; read custom materials from a design library. |

The manual's material tables come from this command, so they stay in step with the code: run
`materials --markdown optics`, `materials --markdown gem-data`, `materials --markdown built-in`
and `materials --markdown sources`, and paste the output.

## Sapphire growth chemistry

`pleochroma-cli sapphire` works out a lab-grown sapphire from what goes into the crystal. The
charge state of every dopant follows from the Fermi level: the level the dopants, the native
vacancies and the free carriers settle at in the growth atmosphere, at the temperature where
the charge states freeze in. It takes no design file.

```
pleochroma-cli sapphire --dopant Ni=20 --dopant Cr=20 --atmosphere oxidizing
pleochroma-cli sapphire --dopant Cr=40 --dopant Mg=5 --fermi 3.0 --json
```

Every amount is in ppma of all atoms, whatever unit the Material Editor keeps the element in.
Ti, V, Cr, Mn, Fe, Co, Ni, Cu, Mo, Ru and Pd are dopants; Mg, Be, Si and Ge are co-dopants that
move the Fermi level, and go through `--dopant` too. An element that is not offered is refused
with the list.

| Flag | Meaning |
|---|---|
| `--dopant ELEMENT=PPMA` | A dopant and its amount (for example `Cr=20`). Repeat it, each element once; at least one is needed. |
| `--atmosphere NAME` | `reducing`, `neutral` (default), `oxidizing` or `strongly_oxidizing`. |
| `--growth melt` or `flux` | The growth method; flux freezes the charge states in at a lower temperature. Default `melt`. |
| `--fermi EV` | Fix the Fermi level, in eV above the valence band (0 to the band gap, 9.31). The report then names the co-dopant amount that brings the dopants' own level there. |
| `--anneal NAME` | `reducing`, `oxidizing` or `beryllium`: an anneal after growth sets the atmosphere and temperature again. Repeat it, each once. |
| `--path-mm MM` | The path through the stone for the color, in millimeters (default 5). |
| `--json` | One JSON object with the same data. |

The text report names the conditions (growth, atmosphere, freeze-in temperature in degrees
Celsius, whether an anneal set them), the Fermi level used and the dopants' own, the charge
states of each element with their shares above 0.5 % (and whether its levels are only
estimates), the native vacancies in ppma, with `--fermi` the line "Mg 45.2 ppma brings the
Fermi level to 3.30 eV", the crystal check (Passes, At Risk or Fails) with each reason and its
rule, and the unpolarised color as CIE L\*a\*b\* under D65 and illuminant A with the sRGB hex.

## Several designs

Every command that takes a design (`info`, `solve`, `metrics`, `validate`, `optimize`,
`retarget`, `sweep`, `snap-meets` and `export`) takes several, and a shell glob expands as usual. Each design
runs as the command would run on it alone, in the order given: its report, its notes and its
output file are the ones the same command gives that file by itself. With one design nothing
changes, byte for byte. (`render` and `tilt-video` take one job file, not designs, and
`explore` takes one design: a run of it is long, and two designs give a usage error.)

- **Standard output.** Text reports follow one another, each under a `==> FILE <==` line with
  a blank line between them, as `head` does. JSON reports follow one another as complete
  documents with nothing between them (`jq` reads such a stream as it is). `metrics --csv`
  prints its header line once and one row for each design (the first column names it). A design
  whose report went to its `--out-dir` file adds nothing.
- **Standard error.** What a design printed there (notes, `error: ...`) comes under the same
  `==> FILE <==` line. When any design failed, the last line reads
  `error: N of M design files failed`.
- **Output files.** `--out FILE` (and `--csv FILE` of `sweep`) names one file, so a line with
  several designs and one of them is refused (exit code 1). `--out-dir DIR` writes one file for
  each design instead, named after the design without its extension and given the extension of
  the output: `DIR/<name>.psdd` for `solve`, `optimize`, `retarget` and `snap-meets`; `.txt`, `.json` or `.csv`
  for a report written by `info`, `metrics` and `validate`; `.csv` for `sweep`; the chosen format
  for `export`, which then needs `--format` (`DIR/<name>.asc`, `.psdd`, `.gcs`, `.html` or
  `.pdf`).
  `DIR` must exist (exit code 3 otherwise, before anything runs), and two designs that would get
  the same file name (`a/x.asc` and `b/x.gem`, or `x.asc` and `X.ASC`: names are compared
  without regard to case) are refused before anything runs, so one file never replaces another.
  `--out-dir` works with one design too. Give `--out` or `--out-dir`, not both.
- **Failures.** A design that fails prints its error under its name, and the others still run.
  The files of the designs that worked are written even so (a design that was refused never
  leaves one behind). The exit code is that of the first design that failed (1, 2, 3 or 5);
  when none failed it is 4 if a `validate` verdict is Problem or `snap-meets` left a tier with
  no meet point or cut facets away, else 0.

```
pleochroma-cli validate stones/*.psdd --json --out-dir reports
pleochroma-cli retarget round.psdd cushion.psdd --material Sapphire --out-dir sapphire
```

## Material, lighting and the library

- `--material NAME` is a built-in material, or a custom one found in the library given with
  `--db`, or one the design file carries itself.
- `--ri N` is a bare refractive index (above 1, at most 5): a flat, non-dispersive material.
- With neither flag, a command that scores uses the design's own material. A design with none
  is scored as the built-in material the refractive index its file records matches and the report
  says so; when none matches, the command stops and asks for `--material` or `--ri` (the
  Optimize tab does the same). An unknown `--material` is a command-line mistake and ends with exit
  code 1. A material the design itself names that neither the built-ins, `--db` nor the file's
  own snapshot hold is refused with exit code 2. Neither falls back silently.
- When a saved `.psdd` file names a custom material of the `--db` library (for example
  after `retarget --material`), the material's numbers are saved inside the file
  (`[material.custom]`), as the desktop's Save does, so the file opens without `--db`.
- `--db FILE` is a design library (`facet_diagrams.sqlite`). It is opened **read-only**; the
  CLI never writes to it.
- `--lighting NAME` (`metrics` only) is a second light to look at the stone under. No rating
  follows it: every rated figure stays under the grading tray, and the text and JSON reports add
  the block "In this light" (see [Figures of metrics](#figures-of-metrics)). The names are
  `daylight`, `incandescent`, `ring`,
  `spotlight`, `iso` (or `grading`: the grading tray, the default), `tent`, `dome` (sky only, no sun),
  `sun` (sky plus a real 0.27° sun, about 82 % of the light), `tray` (the white tray lit from below, even walls), `shop`, `window`,
  `illuminant-a` (2856 K) or `aset` (contrast view: green 0-45°, red 45-75°, blue 75-90°, black below the horizon).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Done. |
| 1 | The command line is wrong (unknown command or flag, missing value, bad number). |
| 2 | The design cannot be used (it does not solve or close), or a result was refused. Nothing is written. |
| 3 | A file could not be read or written. |
| 4 | The command worked and found something left to do: the `validate` verdict is Problem, or `snap-meets` left a tier with no meet point or cut facets away. |
| 5 | `render` and `tilt-video` only: the render failed or was stopped. |

A file named by `--out` (or by `--csv` for `sweep`) is written only when the command ends with
code 0 (or 4 for `validate` and `snap-meets`). A command that refuses its result never leaves a
file behind.
With several designs each design is its own command: see [Several designs](#several-designs).
Each file that is written is noted on standard error (`wrote FILE`). Reports go to standard
output; notes and errors go to standard error.

A `.psdd` file can hold a value this build cannot use (a damaged refractive index range, an
unreadable meet pick, a material curve it cannot read, an attachment of an unknown kind and the
like). Every command that opens the file says each on standard error, as `note: FILE: ...`;
standard output is the same with or without these lines. A file the command writes can lack such a
value.

A file saved as a draft, and what the converter of a `.gem` or `.gcs` file had to assume, stand in
a command's report under `Notes`. `export` and `census` print no such report and say them on
standard error in the same `note: FILE: ...` form.

## Output

Text, `--json` and `--csv` output are deterministic: the same command on the same files prints
the same bytes. Numbers have a fixed number of decimals (never the shortest round-trip form), lists have a
fixed order, JSON objects come out with sorted keys, and nothing reads the clock or mints an id.
Only the thread count of a sweep depends on the machine: it sizes its worker pool from the
processor count, but every row is a pure function of its angle and the rows come back in angle
order (flattest first).

At most once every 24 hours a command asks GitHub whether a newer Pleochroma release exists, on
a thread of its own (at most 2 s) that the command never waits for, and remembers the answer in
`update-check.json` (in `%LOCALAPPDATA%\pleochroma`, `$XDG_STATE_HOME/pleochroma` or
`~/.local/state/pleochroma`). When a newer release is known, the command prints one line to
standard error when it ends, `info: Pleochroma 0.7.3 is available (this is 0.7.2): <release
page>`. Standard output is never touched, and up to date, offline or any other failure prints
nothing. `--no-update-check` (anywhere on the command line) or the environment variable
`PLEOCHROMA_NO_UPDATE_CHECK` (any value) skips the check.

GPU builds on Linux apply the same Mesa RADV workaround as the desktop app and the worker. Mesa's
RADV driver (the open AMD Vulkan driver) mis-schedules the GPU kernel, so some zoned stones (opal)
and stones with oriented inclusions render wrong on it; before anything else starts the tool sets
`ACO_DEBUG=nosched` (about 10 % slower GPU) and gives Mesa's shader cache a folder of its own
(`pleochroma-cli` in your user cache folder). By default this is on only when the machine has an
AMD GPU on the `amdgpu` kernel driver, so NVIDIA and Intel machines are left alone.
`--radv-workaround off` (anywhere on the command line) or the environment variable
`PLEOCHROMA_RADV_WORKAROUND=off` starts without it, `--radv-workaround on` forces it on, and an
`ACO_DEBUG` you set yourself is always left alone. Builds without the `gpu` feature accept and
ignore the option.

The keys, columns and units of `metrics` are listed under
[Figures of metrics](#figures-of-metrics).

The two girdle figures read the girdle in two places:

- `girdle_pct_of_width` is the full height of the girdle faces, from their highest corner to
  their lowest, as a percentage of the width. On a brilliant it includes the small scallops the
  break facets cut between the girdle corners, so it reads well above the girdle a cutter
  measures. It is the figure the total depth adds up with (crown + girdle + pavilion), and it is
  unchanged.
- `girdle_line_pct_of_width` is the girdle read at its LINE: at the corners where the girdle
  faces meet and at the ends of level edges, where the editor's proportion verdict, its Preform
  readouts and the cutting sheet read it. It is the THINNEST thickness there, the one that
  matters for durability (a girdle that is not level reads a range in the editor; the verdict's
  "The girdle is not level" check reports it). It is empty in CSV, `null` in JSON and `n/a` in
  text when the stone has no girdle line: no girdle tier, or no crown or pavilion facet reaching
  the girdle faces.

## Figures of metrics

The rated figures are measured under the grading tray: an even dome of light that stays with the
viewer, and a head of 16 degrees with a soft edge. `lighting` in the report is always `iso`
(the grading tray) and `table_up_rating` always `standard`, whatever `--lighting` says. Every
report names the model of its figures, `figure_model`. `--json` puts the figures in `figures`
with sorted keys; `figure_model` and `tilt_range_deg` are keys of the report itself. A figure
the stone has no value for is `null` in JSON, empty in CSV and `n/a` in text.

### Rated figures

The rows are in the order of the CSV columns, which follow `design`, `material`,
`refractive_index` and `lighting`. The `tilt_*` keys and `tilt_motion` need `--tilt`, and
`tilt_range_deg` needs `--tilt-range`. `--pattern` puts its columns before `tilt_range_deg`
(see [Pattern figures](#pattern-figures)). Percentages have two decimals.

| Text label | Key | Unit | Meaning |
|---|---|---|---|
| Brilliance | `table_up_brilliance_pct` | percent | Light that comes back to the viewer through the stone, table up. |
| Windowing | `table_up_windowing_pct` | percent | Share of the face that is see-through: half or more of a spot's light goes out of the back. |
| Extinction | `table_up_extinction_pct` | percent | Share of the face that reads dark and is not a window. |
| Fire | `table_up_fire_index` | percent | Light that comes back able to show a spectral color under a small lamp, in percent of the light that falls on the face; 0 to Brilliance. |
| Scintillation | `table_up_scintillation_pct` | percent | Mean swing in lightness of a spot when the stone is rocked by 3 degrees. |
| Brilliance | `tilt_brilliance_pct` | percent | Mean of the rated tilt curves. |
| Windowing | `tilt_windowing_pct` | percent | Mean of the rated tilt curves. |
| Extinction | `tilt_extinction_pct` | percent | Mean of the rated tilt curves. |
| Table, of width | `table_pct_of_width` | percent | Table width. |
| Crown height, of width | `crown_pct_of_width` | percent | Crown height. |
| Pavilion depth, of width | `pavilion_pct_of_width` | percent | Pavilion depth. |
| Girdle thickness, of width | `girdle_pct_of_width` | percent | Full height of the girdle faces. |
| Total depth, of width | `total_depth_pct_of_width` | percent | Total depth. |
| Length to width | `length_to_width` | ratio | Length divided by width. |
| Volume over width cubed | `volume_over_width_cubed` | ratio | Volume divided by the cube of the width. |
| Yield, of the rough | `yield_pct` | percent | Volume of the stone against the rough. |
| Facets | `facets` | count | Number of facets. |
| Tiers | `tiers` | count | Number of tiers. |
| Warnings | `warnings` | count | Number of manufacturability warnings. |
| Girdle line, of width | `girdle_line_pct_of_width` | percent | Thinnest thickness at the girdle line. |
| Contrast | `table_up_contrast` | 0 to 100 | See [Contrast and the zone shares](#contrast-and-the-zone-shares). |
| Zone red, 45-75 deg | `table_up_aset_red_pct` | percent | Share of the face in the red zone. |
| Zone green, 0-45 deg | `table_up_aset_green_pct` | percent | Share of the face in the green zone. |
| Zone blue, 75-90 deg | `table_up_aset_blue_pct` | percent | Share of the face in the blue zone. |
| Zone dark | `table_up_aset_dark_pct` | percent | Leak plus lost. |
| Zone dark: leak | `table_up_aset_leak_pct` | percent | The main path of a spot leaves through the pavilion. |
| Zone dark: lost | `table_up_aset_lost_pct` | percent | Too much of a spot's light is not followed to an exit. |
| - | `tilt_range_deg` | degrees | The range of `--tilt-range`. |
| - | `figure_model` | number | The model of every figure of the report. |
| Glare | `table_up_glare_pct` | percent | Light the outside of the stone reflects to the viewer. |
| Head shadow | `table_up_head_shadow_pct` | percent | Light the viewer's head blocks. |
| Leak | `table_up_leak_pct` | percent | Light that goes out of the back. |
| Dark sky | `table_up_dark_sky_pct` | percent | Light that leaves toward a dark part of the sky. |
| Unresolved | `table_up_unresolved_pct` | percent | Light that is not followed to its exit. |
| Lit face | `table_up_lit_pct` | percent | Share of the face that is lit; with Windowing and Extinction it makes 100. |
| Extinct by the head | `table_up_extinct_by_head_pct` | percent | Share of the face that is dark because of the head. |
| No head | `table_up_brilliance_no_head_pct` | percent | Brilliance without a head. |
| Head 10 deg | `table_up_brilliance_head_10_pct` | percent | Brilliance with a head of 10 degrees. |
| Head 23 deg | `table_up_brilliance_head_23_pct` | percent | Brilliance with a head of 23 degrees. |
| Head 30 deg | `table_up_brilliance_head_30_pct` | percent | Brilliance with a head of 30 degrees. |
| Windowing from 10 % | `tilt_to_window_state` | word | `crossed`, `never` (no tilt up to 90 degrees) or `unavailable`. Needs `--tilt`. |
| Tilt to window, degrees | `tilt_to_window_deg` | degrees | The smallest tilt at which 10 % of the face windows; empty unless the state is `crossed`. Needs `--tilt`. |
| Tilt motion | `tilt_motion` | word | `rocked`: the light and the head stay with the viewer. |
| Table-up figures rated under | `table_up_rating` | word | Always `standard`. |
| Fire not judged | `table_up_fire_unpaired_pct` | percent | Light whose colors leave through different facets; the Fire figure leaves it out. For comparison only: it feeds no score. |
| Mean color spread | `table_up_fire_spread_deg` | degrees | The mean angle between the blue and the red of the light that comes back. For comparison only: it feeds no score. |
| Rock difference | `table_up_rock_difference` | 0 to 100 | How differently the face looks between two views 6 degrees apart; higher looks more glittering. For comparison only: it feeds no score. |

### In this light

With a `--lighting` other than the grading tray the text and JSON reports add the figures as the
app's view card reads them in that light: the block "In this light", in JSON `in_this_light` with
`lighting` (the preset's name) and `figures`. 100 % is a sheet of white paper in the same light.
A light that gives white paper none reads "No light in this view to measure." The CSV has no
columns for them.

| Text label | Key | Unit | Meaning |
|---|---|---|---|
| Lighting | `light_lighting` | word | The preset. |
| Head shadow, degrees | `light_head_deg` | degrees | The head of that light; empty where its picture has none. |
| Brilliance | `light_brilliance_pct` | percent | As above, in that light. |
| Fire | `light_fire_index` | percent | As above, in that light. |
| Scintillation | `light_scintillation_pct` | percent | As above, in that light. |
| Windowing | `light_windowing_pct` | percent | As above, in that light. |
| Extinction | `light_extinction_pct` | percent | As above, in that light. |
| Contrast | `light_contrast` | 0 to 100 | As above, in that light. |

### Chosen sky

`--sky standard|walk-around|even-dome|fading-dome|mid-dome`, `--head DEG` (0 or 3 to 88,
default 16) and `--hard-head` add the figures under that sky and head. They are diagnostics and
move no rated figure. `standard` is the rated dome, `walk-around` the dome that turns with the
stone, `even-dome` the light of the standard for comparing other heads, `fading-dome` fades
toward the horizon and `mid-dome` is brightest at 45 degrees. `--head` or `--hard-head` without
`--sky` means `standard`. A hard head edge needs `even-dome`, `fading-dome` or `mid-dome`. In
JSON they are `sky_diagnostic` (`sky`, `head_deg`, `head_edge`, `figures` and with `--tilt`
`tilt_curve`). In CSV they follow the rated figures.

| Text label | Key | Unit | Meaning |
|---|---|---|---|
| Sky | `sky` | word | The sky. |
| Head, degrees | `sky_head_deg` | degrees | The head's angle. |
| Head edge | `sky_head_edge` | word | `soft` or `hard`. |
| Brilliance | `sky_brilliance_pct` | percent | Brilliance under this sky. |
| Glare | `sky_glare_pct` | percent | Glare. |
| Brightness | `sky_brightness_pct` | percent | Brilliance plus Glare. |
| Head shadow | `sky_head_shadow_pct` | percent | Head shadow. |
| Leak | `sky_leak_pct` | percent | Leak. |
| Dark sky | `sky_dark_sky_pct` | percent | Dark sky. |
| Unresolved | `sky_unresolved_pct` | percent | Unresolved. |
| Windowing | `sky_windowing_pct` | percent | Windowing. |
| Extinction | `sky_extinction_pct` | percent | Extinction. |
| Lit face | `sky_lit_pct` | percent | Lit face. |
| Extinct by the head | `sky_extinct_by_head_pct` | percent | Extinct by the head. |
| Contrast | `sky_contrast` | 0 to 100 | Contrast. |
| Fire | `sky_fire_index` | percent | Fire. |
| Scintillation | `sky_scintillation_pct` | percent | Scintillation. |
| Rock difference | `sky_rock_difference` | 0 to 100 | Mean lightness difference between the two opposite rock poses. |
| Brightness, tilt average | `sky_tilt_brightness_pct` | percent | Needs `--tilt`. |

With `--tilt` the CSV also has `sky_tilt_curve_tilt_deg` (the tilts) and, for each axis at 0,
45, 90 and 135 degrees, `sky_tilt_curve_<axis>_rated_brilliance_pct`,
`sky_tilt_curve_<axis>_rated_windowing_pct`, `sky_tilt_curve_<axis>_rated_extinction_pct` and
`sky_tilt_curve_<axis>_sky_brightness_pct`; each cell holds the whole curve, `;` between values.

### Precision

`--precision` compares every figure with the same figure on the grid shifted by half a cell, on
grids of 24 and 48 spots across. The lights are `standard`, `sky` (with `--sky`) and a
`--lighting` other than `grading` or `aset`, by its own name (table up only). `--tilt` adds the
means and largest differences over the tilts (`standard` and `sky`), `--pattern` the two pattern
grids, the dark pocket (on 64 spots across and on the 40 a search screens with) and, for a
colored stone, the lightness of the three regions (40). In JSON the entries are the array `precision`; in CSV there is one line per comparison, with
the whole row of figures before these columns (the JSON keys are the names without
`precision_`). Values have four decimals; an absent one is empty.

| Column | Meaning |
|---|---|
| `precision_figure` | The figure's name, for example `fire_index`. |
| `precision_unit` | `percent`, `score` (0 to 100), `arcmin`, `L*` or `value`. |
| `precision_light` | `standard`, `sky` or the lighting's name. |
| `precision_grid` | Spots across: 24 or 48; 64 for the pattern figures; 40 for the screening dark pocket and the region lightness. |
| `precision_value` | The value on the grid. |
| `precision_shifted_value` | The value on the shifted grid. |
| `precision_abs_difference` | The difference of the two, without sign. |
| `precision_sample_kind` | `cells`, `poses` or empty. |
| `precision_samples` | The samples of the grid. |
| `precision_shifted_samples` | The samples of the shifted grid. |
| `precision_common_samples` | The samples both have. |
| `precision_status` | `compared`, `missing_reference`, `no_common_hits`, `not_measured` or `absent`. |

### Range of refractive indices

With `--ri-range --csv` the report is the table of the range instead, with the columns `design`,
`material`, `refractive_index`, `lighting`, `ri_low`, `ri_high`, `high_bound_calibrated`, `row`,
`n`, `windowing_table_up_pct`, `windowing_tilt_pct`, `brilliance_tilt_pct`,
`extinction_tilt_pct` and `figure_model`.

### Refused combinations

These end with exit code 1 and these words:

- `--tilt-range needs --tilt`
- `--aset-grid prints into the text report: leave out --json and --csv`
- `give one of --json and --csv, not both`
- `--hard-head needs --sky even-dome, fading-dome or mid-dome: the standard sky is one of this program's own motions, and no figure of those has a hard head edge` (the same for `walk-around`)
- `with --ri-range, --csv is the table of the range: leave out --sky, --head, --hard-head and --precision`

## Contrast and the zone shares

The table-up figures of `metrics` include the zone shares of the face-up view and one Contrast
figure, both read from the 48 x 48 grid of spots of the table-up view (the stone seen from
straight above; only the spots on the stone count), traced at 589 nm. The zones do not depend on
`--lighting`, and neither does the rated Contrast.

The zones sort each spot by its main path: the strongest path of light through the stone there
(the reflection off the surface does not count). Elevations are measured above the plane across
the line of sight, so the center of the view is 90 degrees; table up, that plane is the girdle
plane. Red, green and blue are the zones of the Contrast View (ASET-Style) lighting, nominally
green 0 to 45, red 45 to 75 and blue 75 to 90 degrees. The lighting blends the two edges from
43.4 to 46.6 and from 71.1 to 80.4 degrees (Pleochroma's own smoothing of the sharp limits), so
the shares can differ slightly from a count with hard edges. Zone dark is leak (the main path
leaves through the pavilion, or below the plane) plus lost (the spot has no such path, or more
of its light is not followed to an exit than the path carries). Red, green, blue, leak and lost
add up to 100 percent. Only leak corresponds to ASET leakage, and it is not the Windowing
figure, which counts the spots that send half or more of their light out of the back.

Contrast is Pleochroma's own measure, not an AGS or GIA figure (they describe contrast in words,
not with a formula). Call `l` the lightness of a spot: the CIE lightness L* of all the light the
eye gets from it, the surface reflection included, divided by 100, with white as 1. Then

```
Contrast = 100 x mean over neighboring spot pairs of |l(spot) - l(neighbor)|
```

over the left-right and up-down neighbors that are both on the stone (0 when there is none). It
is 0 for an evenly bright or evenly dark face and 100 for a checkerboard of black and white
spots. A higher value means a more finely broken pattern of bright and dark, not a better grade.

`--aset-grid` (text report only; it is refused with `--json` and `--csv`) prints the lightness of
every spot in percent, so the figure can be recomputed by hand: 48 rows from the top of the view
down, 48 columns from left to right, `.` for a spot off the stone, then a line giving the number
of pairs and the Contrast of the grid. The values are printed with one decimal, so the mean
difference of neighboring printed values agrees with Contrast to about a tenth of a point. With
`--sky` the grid is that of the chosen sky.

```
Lightness per cell, percent (48 x 48, as seen face-up; '.' = off the stone):
     .     .     .     .     .   0.0  20.0 ...
...
Contrast = 100 x mean |difference| over the 328 left-right and up-down pairs = 27.31
```

`sweep` lists Contrast with its other figures (table, JSON key `contrast`); in its CSV the
`contrast` column and the six zone columns (`aset_red_pct` and the others) follow `notes`, and
`figure_model`, the number of the model the figures were computed with, is the last column.

ASET is a registered trademark of the Gemological Institute of America, Inc. (GIA). Pleochroma is
not affiliated with or endorsed by GIA or the American Gem Society.

## Pattern figures

`metrics --pattern` adds the figures of the face pattern, by region, the figures Design Paths
reads (the manual's Chapter 31). They come from one stack of 13 poses on a 64 x 64 grid of points
fixed to the stone: table up, then the stone rocked 2, 4 and 6 degrees about two axes, both ways.
The face is split into thirds by distance from the center: `center`, `mid` and `rim`, plus the
whole `face`. The pattern, the windowing at small tilts and the region lightness are all
measured under the grading tray whatever `--lighting` says, as the app's Paths ratings are.
The figures depend on the grid, so compare them between designs on one grid. Without the flag
the output is unchanged.

With `--csv` the figures are appended as columns, after the figures that come first and before
`tilt_range_deg`; `--json` adds them to `figures`; the text report prints them in blocks of
their own. Each name is `pattern_<region>_<figure>`, with the region `center`, `mid`, `rim` or
`face`:

| Figure | Meaning |
|---|---|
| `lit_pct`, `observer_pct`, `dark_pct` | Shares of the cells table up: bright, the viewer's reflection, dark. |
| `zone_high_pct`, `zone_low_pct`, `zone_overhead_pct` | Where the light that returns comes from: high in the sky, low, overhead. |
| `light_mix` | 0 to 100: how evenly the four shares (high, low, overhead, dark) are spread. |
| `static_pct` | Share of cells with the same lit state in every pose of the rock. |
| `flip_pct` | Mean share of cells whose lit state differs from table up, over the rock poses. |
| `grain_pct` | Mean size of a virtual facet (cells that reach the light along the same facet path), as a percent of the face. |
| `edge_pct` | Share of neighboring cell pairs with different lit state, over all poses. |
| `direction_spread_deg` | Mean angle between the exit directions of neighboring bright cells. |
| `virtual_facets` | The count of virtual facets. |
| `overhead_contrast` | Mean neighbor difference of the overhead share. |

Face-wide there is also `pattern_dark_pocket_pct` (the largest connected patch that is dark in
most poses, in percent of the face), `pattern_window_tilt_5_pct`, `pattern_window_tilt_10_pct`,
`pattern_window_tilt_15_pct` and `pattern_window_tilt_20_pct` (the windowing at those tilts,
each the mean over the four tilt axes in both directions: the small-tilt windowing; they do not
depend on `--tilt` or `--tilt-range`), and `pattern_model_version`. For a colored stone (a
material that absorbs light) three more figures give the lightness L* of the regions:
`pattern_center_lightness`, `pattern_mid_lightness` and `pattern_rim_lightness`; for a material
that does not absorb they are empty in CSV, `null` in JSON and `n/a` in text.

**The second grid.** To read how much of a difference is only sampling, every figure above is
printed a second time for a second grid, shifted by half a cell, under the same name with the
prefix `pattern_grid2_` (for example `pattern_grid2_center_observer_pct`). Two figures that
agree on both grids can be trusted more than one that moves between them. The second grid has
no dark pocket, no small-tilt windowing and no model version of its own. `--pattern` therefore
traces two stacks. The text report prints them in four blocks headed "Second grid, shifted by half a cell",
one each for the center, the mid ring, the rim and the whole face.

`--pattern` adds no tilt average: the tilt rows stay the `--tilt` means. With `--ri-range --csv`
the CSV is still the RI table, so the pattern figures are in the text and JSON reports only.

## Optimize

- `--budget N` is the evaluation budget of the coordinate stage (default 800), shared by all
  starts.
- `--starts N` is how many starting arrangements the search tries, 1 to 32 (default 8). Your own
  design is always start 1. Each start gets at least four sweeps of the free tiers, so a budget
  too small for that runs fewer starts, and `--starts 1` is the plain single descent. The result
  depends only on the design, the flags and `--seed`, never on the number of processor cores.
- `--preset NAME` is `balanced` (default), `brilliance`, `low-windowing`, `low-extinction`,
  `keep-weight`, `lighten-dark` or `intensify-pale`. The last two also steer the face-up tone
  of a colored material.
- `--seed N` is the search seed (default 0): the same inputs give the same result.
- `--candidates N` is how many ranked candidates to keep, 1 to 5 (default 3).
- `--vary-anchored` turns pinned (scale-reference) tiers about their girdle edges too. It is
  on by default when every tier is pinned, as in the tab. The table and the culet are never
  turned; with it on, their depth can follow the meets. The girdle stays.
- The search scores under the grading tray; there is no `--lighting`.
- The Score column is 0 (worst) to 100 (best): higher is better. `--json` keeps `score` as the
  search's own loss (lower is better) in `start` and in every candidate, and adds
  `display_score`, `100 - score` clamped to 0 to 100, which is the number the table prints.

## Design Paths

`explore` does from a script what the Paths mode of the editor does (the manual's Chapter 31):
it looks for different, cuttable ways to continue a design. Optimize only turns facet angles;
`explore` also adds, splits, merges and removes tiers, changes the table and the crown and turns
index sets, and keeps only what a cutter can still cut: a closed stone, a level girdle, no new tier
without a meet point, no facet too small to polish. It takes one design. The design is never
changed: a path is a report, and `--write-designs` writes each one as a new `.psdd` for
inspection, never over the input. It scores on this computer under the grading tray, so there is
no `--lighting`, no render server and no picture.

```
pleochroma-cli explore <design> [--material NAME | --ri N]
      [--budget quick|standard|thorough] [--steps N] [--rate-tilt 30|90] [--paths N]
      [--seed N] [--moves LIST] [--block pavilion|crown] [--keep-outline yes|no] [--keep-meets yes|no]
      [--add-facets yes|no] [--remove-merge yes|no] [--table-crown yes|no]
      [--json | --csv] [--out FILE] [--write-designs DIR] [--quiet] [--db FILE]
```

| Flag | Meaning |
|---|---|
| `--material NAME`, `--ri N` | Score in this material, or in a flat material of this index, instead of the design's own. |
| `--budget SIZE` | `quick`, `standard` (default) or `thorough`: how many designs are tried and how far each is refined. Quick tries at most six move types and does not refine. Quick makes one move per path, standard up to three and thorough up to five. |
| `--steps N` | The most moves one path holds, 1 to 5 (default: the run size's own). Each step carries the best designs of the step before on and tries moves on them. Progress lines of a run of several steps read `explore: step 2/3: ...`. |
| `--rate-tilt DEG` | The range the tilt is rated over, `30` (default) or `90` degrees from table up. The tilt rows are headed "Rated tilt, to ±30°" (or ±90°), and the JSON and CSV carry `tilt_rating_range_deg`. There is no `--tilt-range`: the displayed tilt average of a path is `metrics --tilt --tilt-range DEG` on the design `--write-designs` wrote. |
| `--paths N` | The most paths to return, 1 to 10 (default 8). |
| `--seed N` | The run seed (default 0). The same inputs give the same result, whatever the number of cores. |
| `--moves LIST` | Only these move types, separated by commas: `culet`, `split`, `table`, `star`, `crown`, `pavilion`, `break`, `girdle`, `merge`, `remove`, `pair` or `turn`. `M1` to `M12` name them in that order too; `--families` is the same flag. |
| `--block NAME` | Only the pavilion or only the crown. |
| `--keep-outline yes\|no` | Keep the girdle outline (default `yes`). With `no`, girdle facets are tried too and a path may change the outline; it is badged Outline changed. |
| `--keep-meets yes\|no` | Refuse a design with more tiers without a meet point than yours (default `yes`). |
| `--add-facets`, `--remove-merge`, `--table-crown` (`yes\|no`) | Whether the run may add facets (`culet`, `split`, `star`, `break`), merge or remove tiers (`merge`, `remove`), or change the table (`table`). All default to `yes`. |
| `--json`, `--csv` | JSON with sorted keys, or a header line, a row for your design and a row for each path. |
| `--out FILE` | Write the report to `FILE` instead of printing it. |
| `--write-designs DIR` | Write each path as `DIR/<design>_path<NN>_<move>.psdd`. `DIR` must exist, and is checked before the run starts. |
| `--quiet` | Print no progress lines. Without it, one line per stage goes to standard error, prefixed `explore: `. |
| `--db FILE` | A design library, for custom materials. |

**The text report** starts with the run (the model versions, the rated range, where it was
scored), the design's own figures and the weaknesses found in it. Then it lists the paths: for
each, the move type and its parameters, the weakness it addresses, every figure with its value
and its change against your design, the cuttability badges (Meet-point appears only when no tier
lacks a meet point), the utility and the costs. It ends with what was tried: for each move type
the designs tried and why they were dropped, and the sentence of a short or empty result. A change
prints signed, and `0.00` when it rounds to nothing.

**JSON and CSV.** Every figure has a key and, in CSV, a second column `<key>_change`. The figure
keys are the table-up keys of `metrics` (`table_up_brilliance_pct`, `table_up_windowing_pct`,
`table_up_extinction_pct`, `table_up_fire_index`, `table_up_scintillation_pct`,
`table_up_contrast`), `rated_tilt_brilliance_pct`, `rated_tilt_windowing_pct` and
`rated_tilt_extinction_pct` (the means over the rated range), `pattern_window_tilt_5_pct` to
`pattern_window_tilt_20_pct`, the pattern figures that `--pattern` of `metrics` prints, by
region (`pattern_center_observer_pct`, `pattern_center_light_mix`, `pattern_center_static_pct`,
`pattern_center_flip_pct`, `pattern_center_grain_pct`, `pattern_center_virtual_facets`,
`pattern_face_observer_pct`, `pattern_face_static_pct`, `pattern_face_flip_pct`,
`pattern_face_edge_pct`, `pattern_dark_pocket_pct`) and the stone (`yield_pct`, `carat_weight`,
`depth_pct_of_width`, `table_width_pct_of_width`, `crown_height_pct_of_width`,
`pavilion_depth_pct_of_width`, `smallest_facet_mm`, `facet_count`, `tier_count`). `model_version`,
`pattern_model_version` and `tilt_rating_range_deg` are in the JSON, and on every CSV row.

The JSON header also gives the depth of the run: `steps`, `carry` (the designs carried on after
each step), `probe_per_family`, `probe_evaluations`, `refine_scope` (`seed`, `blocks` or `stone`),
`later_seeds_per_family`, `later_probe_per_design` and `later_keep_per_design`. Each path has a
`steps` array with one object per move, from the first to the path's own: `family`, `params`,
`utility` (the design after that step, scored against your design) and `figures` when the step was
measured in full (every step of a shown path is). A path of one move has one entry. Each move type in `tried` also has
`same_as_earlier`, the designs dropped because the run had met the same stone before. The text
report lists the steps of a path of several moves under its `Moves so far` line, for example
`step 1: Culet facets  +0.42`.

`explore` exits 0 when it finished; the other codes are the usual ones (1 for a wrong command
line, 2 for a design that cannot be used, 3 for a file that could not be read or written).

## Retarget

`retarget` adapts a design to another material exactly as the dialog does: every facet that
moves turns about its girdle corners, and the result is checked with the dialog's validity
gate: a closed stone, a girdle that survives, a table that stays flat and facets that do not
vanish.

- `--mode shift` (default) is the Shift only: the pavilion gets just steep enough to stay safe
  in the material (every pavilion facet ends 2 degrees over the critical angle, or with the
  margin it had if that was less), and the crown follows. A material with a higher index
  needs no angle to move: the report lists no changed tier and the saved file differs in its
  material only. `--mode optimize` runs a search
  around it (`--range`, `--budget`, `--seed`, `--preset`). The table and culet
  heights move with the new angles, so that every facet keeps the corners it met. By default the search keeps the design's look: it only
  accepts stones in which every facet row keeps its share of the crown, pavilion or girdle
  within a fifth and the rows keep their order of steepness, and it scores every option with
  a penalty for drifting from the design's table size and crown-to-pavilion ratio. When the
  Shift result itself changes the look and the search finds no stone that keeps it, the search
  starts again from the largest part of the Shift change that keeps the look and lists the
  Shift result after the options that keep the look. The note about that start also quotes
  the first option's score next to the best score of a listed option that changes the look,
  when that one is higher, so the cost of keeping the look is visible. When no valid option keeps the look even
  then, it runs without the first limit and a note says so; `--no-keep-look` drops all of it.
  A changed look is named in the verdict's details either way (`verdict.look` of the JSON
  report is `kept` or `changed`, `search.look_start` tells whether the options come from the
  second start, `search.look_fallback` whether the run without the limit was needed and
  `search.whole_start` whether they come from the second start at the whole change of the
  critical angle, which a Shift that moves the pavilion only part of the way also tries).
  `--range DEG` is how far either side of each angle the search may move (above 0 and at
  most 45, default 6), `--budget N` its evaluations (default 300) and `--preset NAME` what it
  favours (default `balanced`, the names are those of `optimize`).
- The crown follows the pavilion's stretch by default (`--crown-follow`, accepted for symmetry):
  every crown angle's tangent is scaled by the same vertical stretch the pavilion gets, so the
  stone keeps its silhouette and table size, and the verdict line quotes the stone's depth.
  `--crown-fraction F` moves the crown by that share of the pavilion's shift instead (0 leaves
  it where it is). `--crown-ratio` scales the crown angle by the ratio of the two critical
  angles instead. Give at most one of the three.
- `--girdle-allowance` is the dialog's "Allow a Thicker Girdle (up to +10 %)": when the new
  angles would pinch the girdle at its corners, the band is thickened by 5 % and then 10 %
  (never thinner) before the result is refused. The plan view, the table and culet size and the
  crown-to-pavilion ratio are kept exactly; the verdict text says which step was used. It is on
  in the dialog and off here unless given; a result that is refused without it may be valid
  with it.
- A refused result prints the report and the reasons, ends with exit code 2 and writes nothing.
- Only a Valid verdict applies, as in the dialog. A change the check could not judge
  (**Unchecked**: the current design itself does not solve or close, so nothing could be
  compared and no retargeted stone exists) is refused with the dialog's own verdict line,
  `Could not check this change. The current design has a problem: ...`. There is no option to
  let one through, because the dialog has none any more either.
- The saved design has the target material set.

## Snap meets

```
pleochroma-cli snap-meets <design>... (--out FILE.psdd | --out-dir DIR | --dry-run)
                          [--max-move MM | --max-move-fraction F] [--db FILE]
```

The cutting sheet's meet column names a point that is already on the stone when the tier is
cut: the stone cut so far, not the finished one. A tier whose facets reach no such point
"floats", and the sheet gives only its depth (`Cut to depth 2.81 mm.`): the cutter has nothing
to stop at and has to set the depth by measurement. A design whose depths were set freely (by
`optimize`, or by hand) often has a few. `snap-meets` fixes what it can:

- It walks the cutting order. Each floating tier that is set by an explicit depth gets the depth
  that puts its plane through the nearest point of the stone cut so far (with the earlier moves
  already made), when that point is within the limit. The anchors (the tiers that set the stone
  size, the centerpoint, the girdle width or the girdle line) never move, and no angle or index
  changes. Then the design is solved again and the meets are worked out once more.
- The limit is 2 % of the stone's size by default (0.2 mm on a 10 mm stone).
  `--max-move-fraction F` sets another share (above 0, at most 1). `--max-move MM` gives it in
  millimeters, which needs the design's girdle width: a design without one refuses it
  (exit code 1) and the message points to `--max-move-fraction`.
- The report has one line for each moved tier, then the facets the new depths cut away, then
  the tiers that still float:

  ```
  P2  0.7662 -> 0.7598  (moved 0.03 mm, now meets P1, G1)
  Cut away by the snap: P3 (all 10 facets) and C3 (3 of 10 facets)
  Still no meet point: T (0.83 mm off)
  ```

  The numbers are the old and the new mast. Distances are in millimeters when the design has a
  girdle width, else a share of the stone's size (`T (1.2 % of the stone's size off)`).
- Moving a depth changes the design. The nearest point can be another point than the designer
  meant (on Pentalume, P2 moves down onto the culet), and the new depths can cut small tiers
  away (on Pentalume, all of P3 and C3).
- The snapped design goes through the same rule as the editor's **Snap to Meets** fix
  (`pleochroma_editor::verdict::judge_snap`): the snap is refused (exit code 2, nothing written)
  when the stone would no longer solve or close, would lose its girdle or get a much thinner one
  (overall or at its corners), or would put the table or the culet on the wrong side of the
  girdle. Facets that are cut away do not refuse it; the rule lists them, tier by tier, and that
  list is the "Cut away by the snap" line.
- Exit code 0 when every tier but the anchors meets a point afterwards and nothing was cut away,
  4 when some tier still floats or the snap cut facets away. The snapped design is written to
  `--out` either way; `--dry-run` writes nothing, even with `--out`. A design that does not
  solve and close, before or after the snap, is refused with exit code 2 and nothing is written.
- Check the optics afterwards (`metrics`, `validate`). `validate` reports the same tiers as "no
  meet point" and names this command; the editor's verdict offers the same move, with the
  default limit, as its **Snap to Meets** fix.

## Census

`census` measures what the meet-preserving gate does to many designs. It is read-only: it
changes no design, and the library (`--db`) is opened read-only. It is the evidence behind
the Retarget and Optimize constants.

```
pleochroma-cli census --templates --fixtures stone.asc --targets diamond,sapphire,quartz,cz,tourmaline --out census.csv
pleochroma-cli census --db facet_diagrams.sqlite --all --targets sapphire --limit 200 --out first200.csv
pleochroma-cli census --templates --targets sapphire --modes optimize --budget 100
```

- One row for each design, target material and mode. A target within 0.005 of the design's own
  refractive index gets no row. A design that cannot be read or captured is one row whose
  `capture` column says why (`no design file` for a library entry without one); a failing design
  never ends the run, and the exit code is 0 whenever the census ran.
- The columns, in order: identity (`source`, `key`, `title`, counts of tiers, planes, pinned,
  meet-derived and named tiers, relations, targets, concave tiers and placements, `gear`,
  `symmetry`, `ri_from`, `target`, `ri_to`, `mode`, `crown_mode`, `shift_part`), the baseline (`capture`,
  `junctions`, `edges`, `live_facets`, `reach_fallbacks_upper_bound`), the verdict under the
  Retarget bounds (`status`, `strategy`, `girdle_step`, `reasons`, `preserved_meets`,
  `added_meets`, `max_residual_norm`), the raw deltas under a policy no stone reaches
  (`census_status`, `d_aspect`, `d_table_pts`, `d_crown`, `d_pavilion`, `d_girdle`,
  `junction_disp`, `travel_width`, `travel_scale`, `excess_depth`, `excess_girdle`,
  `excess_junction`), the branch diagnosis (`branch`, `branch_tiers`, `ideal_spread`), how far
  a refused shift is from keeping the meets and what the gate objects to in it
  (`probe_miss_ppm`, `probe_cut_ppm`, `probe_meets_missed`, `probe_min_edge_ppm`, `probe_gate`,
  `probe_gate_excess_ppm`, `probe_gate_cut_ppm`, `probe_gate_slack_ppm`, `probe_gate_planes`,
  `probe_gate_extra_planes`, `probe_gate_gap_ppm`, `probe_gate_row_ppm`,
  `probe_facet_corners`), four concave columns that stay empty until the concave gate lands, the brilliance percentage of
  the three Retarget optics columns (`score_before`, `score_unchanged_in_target`,
  `score_after`), the pavilion angle in the design, the plan and the result (`pavilion_deg`,
  `pavilion_plan_deg`, `pavilion_after_deg`), and the look of a Valid row's result (`look_status`, `look_share_ratio`,
  `look_share_change`, `look_share_tier`, `look_order_swaps`, `look_order_inversion_deg`,
  `look_shape`, `look_shape_ratio`, `look_options`, `look_options_kept`, `look_fallback`, `look_start`, `whole_start`). `--timings` adds `t_capture_ms`, `t_projection_ms`, `t_solve_ms`,
  `t_validate_ms`, `t_fast_ms`, `t_full_ms`, `iterations` and `rejected`; they are the only
  columns that differ from run to run.
- `reach_fallbacks_upper_bound` counts every tier whose inward reach could not be read, turned
  or not, so it bounds the number of half-length fallbacks a retarget can use.
- `excess_*` is the change left after the turn's travel: the figure the Retarget constants
  bound. A negative excess means the turn alone explains the change.
- `branch` is `none`, `infeasible`, `branch_mismatch` or `unresolved`. It is diagnosed for a
  refused shift by projecting the check's anchored seed and diagnosing the projection's last
  refused probe; a refit attempt the check may have preferred is not reproduced.
- The `probe_*` columns say how far a refused shift is from keeping the design's meets. They
  are read at the state that projection had reached when it stopped (the one with the smallest
  residual, not the last step it tried), at the design's own meets. `probe_miss_ppm` is the
  largest distance of a facet of a meet from that meet, in millionths of the stone,
  `probe_cut_ppm` the deepest another facet cuts a meet away, and `probe_meets_missed` how many
  of the `junctions` are open by more than in the design itself plus the tolerance, or cut
  away. They are empty for a valid row and when the projection gave no state.
- `probe_gate` is the first of the gate's topology checks that state fails, in the gate's own
  order: `arrangement` (the stone's own junctions cannot be read), `facet_gone` (a facet has no
  boundary; `probe_facet_corners` is how many junctions still lie on it), `junction_unmatched`,
  `junction_several`, `junction_taken` (none, several, or an already taken one of the stone's
  junctions carries every facet of an original junction within its bound), `edge`,
  `facet_order`, or `passes` (the refusal is a bound or a rule outside the gate). For a junction
  check, `probe_gate_excess_ppm` is how far the nearest junction of the stone is past the bound,
  `probe_gate_cut_ppm` how far it lies outside another facet past the same bound, and
  `probe_gate_slack_ppm` the original junction's own miss. `probe_gate_planes` is how many
  facets that junction has (one of three facets has no row of its own, so only its position can
  show it), `probe_gate_extra_planes` how many facets the stone's nearest junction carries that
  the original does not (another facet came within the radius), `probe_gate_gap_ppm` how far
  that junction lies from the point where the original's three best-conditioned facets cross in
  the stone, and `probe_gate_row_ppm` the original junction's largest row there.
  `probe_min_edge_ppm` is the shortest edge of the design's network in that state.
- `gemcad_version` and `mast_decimals` describe the `.asc` text (five decimals for GemCad 4.x,
  eight for GemCad 5; empty for a `.psdd` file). `faces`, `valence` (`2E/V`) and `split_ratio`
  (`V/(F-2)`: 1 when every junction is a four-facet meet, 2 when every meet is split into
  three-facet ones) describe the captured network, and `max_slack_ppm` is how far the design
  misses its own meets, in millionths of the stone (at most 300, the identification radius:
  corners closer together than 0.003 mm on a 10 mm stone are one meet).
  `min_edge_ppm` is the shortest edge of that network in the same unit: a short one is a
  meet the design nearly has, two junctions the capture tells apart. `identify_ppm` is the
  radius the capture identified meets at: 300, or what `--identify-ppm N` asked for. That flag
  is an experiment of the shift mode (10 to 5000): it shows how the verdicts move when an edge
  shorter than N millionths of the stone counts as a meet. It changes nothing in the product.
- `shift_part` is the part of the whole change of the critical angle the row moved the
  pavilion by: the part the Shift's own rule gives (0 when no angle has to move, 1 when a
  pavilion facet has less than 2 degrees of margin and keeps exactly what it has), or what
  `--shift-part F` asked for (more than 0, at most 1). That flag is an experiment: the pavilion
  moves by the part F of the whole change instead (1 is the whole change, which keeps every
  margin exactly), the crown follows by its rule for that part, and a search starts from that
  stone. It shows how the verdicts and the brilliance move with the size of the Shift, and
  changes nothing in the product. The three
  `pavilion_*` columns follow the shallowest of the pavilion angles the Shift moves, as a
  magnitude in degrees: `pavilion_deg` in the design, `pavilion_plan_deg` where the plan the row
  ran puts it, and `pavilion_after_deg` in the result of a Valid row, which the gate or a search
  may have turned further. An optimize row whose Shift moves no angle and whose search found
  nothing better reads the design as it is in the target material (its `reasons` say
  `search:nothing better than the design as it is`), so a search that keeps the design shows
  as no change of brilliance, not as an empty row.
- The `look_*` columns compare the result of a Valid row with the design it started from, by
  the guard of the Optimize tab's **Keep the Design's Look**. `look_status` is `kept` when every
  facet row's share of its zone (crown, pavilion or girdle) stayed within a fifth of itself and
  no two rows changed their order of steepness, `changed` otherwise. `look_share_ratio` is the
  largest share change over its allowance (above 1 is past it), `look_share_change` that share's
  change as a fraction of itself, `look_share_tier` its row. `look_order_swaps` counts the pairs
  out of order (at most eight), `look_order_inversion_deg` is the largest. `look_shape` names the
  proportion furthest past Optimize's keep-look bounds (table, crown, pavilion, girdle, aspect),
  which do not follow a turn, and `look_shape_ratio` is its change over its bound. An optimize
  row also counts the options the search lists (`look_options`) and those of them whose shares
  and order are kept (`look_options_kept`), and says whether no valid option kept the look, so
  that the search ran again without the look gate (`look_fallback`, 1 or 0), and whether its
  options come from a second start, the largest part of the Shift change that keeps the look,
  because the stone it started from changes the look and it found none that keeps it
  (`look_start`, 1 or 0), and whether its options come from the second start at the whole
  change of the critical angle, which a Shift that moves the pavilion only part of the way
  also tries (`whole_start`, 1 or 0). The search holds its results to the shares and the order; the Shift
  result is only measured.
- The CSV starts with `# census_version = 9` and ends with the percentile tables as `#` comment
  lines (nearest-rank 50th, 90th, 95th and 100th percentile of each excess over the rows whose
  `census_status` is `valid`, with the current constant and the number of rows it alone would
  refuse), then the look table (for each mode: the Valid rows measured, how many keep shares and
  order, how many have a share past its allowance or rows out of order, and the percentiles of
  the largest share change), then the branch summary. With `--out FILE` the summary is also
  printed.
- `--json` prints one document (`census_version`, `columns`, `rows`, `summary`) instead.
- `--out-dir DIR` (the folder must exist) writes the retargeted `.psdd` of every Valid row as
  `DIR/<key>__<target>__<mode>.psdd`, so a row can be opened in the editor and the Compare
  window. A whole library keeps all those stones in memory until the run ends: shard it.
- Time: one retarget check is dozens of solves. A 2,881-design library at five targets takes
  hours, not minutes. Start with `--targets sapphire --limit 200`, shard with `--offset`, and
  take timings only on a quiet machine. Progress is one line per design on standard error.

## Render jobs

The desktop app collects still exports and tilt videos as render jobs (File > Render Jobs...).
A job is a frozen description of one picture or one video, stored as a `*.job.json` file. These
two commands render such a file with the **same engine the app runs**, so the result is the one
the app would have made, and a coordinator is used through the app's own client. Unlike the
other commands they write their pictures themselves.

```
pleochroma-cli render JOB.job.json [--out FILE.png] [ENGINE OPTIONS] [PICTURE OPTIONS] [--quiet]
pleochroma-cli tilt-video JOB.job.json [--out-dir FOLDER] [--restart] [ENGINE OPTIONS]
                          [PICTURE OPTIONS] [--quiet]

ENGINE OPTIONS
  --engine path|ray           override the job renderer (Ray uses its AA tap count)
  --local cpu|gpu|cpu+gpu      engines of this computer (default cpu+gpu)
  --remote HOST:PORT           a remote coordinator; needs --cert-dir
  --cert-dir FOLDER            folder with ca.pem, client.pem and client.key; needs --remote
  --compute local|remote|both  replace the job's compute choice
  --transfer full|final        replace the job's transfer choice
  --contribute-local           with --transfer final: this computer renders a share too

PICTURE OPTIONS
  --material NAME              the job's stone in another built-in material, at the job's girdle
                               width
  --color-pattern NAME         the stone in a typical color pattern of its material; only its
                               color changes (hexagonal-banding, watermelon, ...), not with
                               --color-variant
  --color-variant KEY          the job's material in a built-in color variant (ruby.thai or thai),
                               at the job's girdle width
  --highlights whiten|keep-color
                               over-bright colors keep their hue and saturation and are dimmed
                               (keep-color, default) or turn paler (whiten); whiten with a
                               coordinator needs --transfer full
  --stone-shadow on|off        override the job's Stone Shadow (`render` and `tilt-video`); needs a
                               studio light with a backdrop
  --tray-reflection PERCENT    override the job's Tray Reflection (`render` and `tilt-video`), the
                               head-on reflectance of the surface under the stone, from 0 (off) to
                               100 (a mirror); needs a studio light with a backdrop
  --stone-pose TILT,TURN[,SPIN]
                               `render` only: stand the stone on the tray in this pose: TILT 0 to
                               180 degrees (90 stands the table upright), TURN and SPIN 0 to 360;
                               written to the job as format 8
```

- `--material`, `--color-pattern`, `--color-variant`, `--highlights whiten`, `--stone-shadow`,
  `--tray-reflection` and `--stone-pose` change the picture, so the job gets a token of its own: a tilt video needs its own `--out-dir`
  (the plain run's folder is another job's), and a later run with the same options resumes its
  frames. The highlight rule is `pleochroma::color::HighlightRule`, set process-wide while the job
  runs.
- `--stone-shadow on|off` sets the job's Stone Shadow, and the job's file format follows it
  (format 3 with the shadow alone, the engine's own format without it and without the Tray
  Reflection; a reflection above 0 makes it format 4 either way, except that a stone with color
  zones makes it format 5, a turned HDR map format 6, an off-centre camera format 7 and a stone
  pose format 8). The map
  is computed at Final
  quality before the first sample; the path cache cannot serve a stone with the shadow, so it
  renders without it and a note says why.
- `--tray-reflection PERCENT` sets the job's Tray Reflection: the surface's head-on reflectance
  `R0` in percent, from 0 (off) to 100 (a mirror), as on the app's slider; the job stores the
  fraction (`4` is stored as `0.04`). About 4 looks like black acrylic or glass on the Black
  backdrop; glancing views reflect more. The job's file format follows it: format 4 when the
  value is above 0 (format 5 when the stone has color zones, format 6 with a turned HDR map,
  format 7 with an off-centre camera, format 8 with a stone pose),
  so an older reader refuses the file. It works together with the Stone
  Shadow. The path cache cannot serve it ("Path cache off: the tray reflection needs paths the
  cache does not keep."), and with the Spectral GPU renderer, where
  the graphics card cannot run it the stone is traced on the processor ("Tray reflection is
  traced on the CPU on this graphics card."); Ray-Traced GPU rendering always runs it. Without a studio
  light with a backdrop the message is "Tray reflection needs a studio light with a
  backdrop.". `tilt-video` takes the flag too and draws the value in every frame.
- `--stone-pose TILT,TURN[,SPIN]` stands the stone on the tray in a pose, in degrees: tilt 0 to
  180 (clamped; 90 stands the table upright), turn and spin 0 to 360 (wrapped). The tray, the
  lights and the camera stay where they are, and the tray drops to the stone's lowest point.
  The job's file format becomes 8 (an older reader refuses it) whatever else it holds, and a
  pose of `0,0,0` leaves the job as it was. Not for `tilt-video`. A value that is not two or three
  numbers is refused: "--stone-pose takes TILT,TURN or TILT,TURN,SPIN in degrees".
- A run renders with exit collection, the estimator of the apps. `--path-cache`,
  `--persist-cache` make that run render with the branching estimator, which they need, with
  one note on standard error ("Estimator: branching for this run (the path cache needs
  it)."). A stone with concave cuts or a ground or rough surface
  renders with branching on every engine. A coordinator renders with the estimator the run
  sends, so `--remote` is allowed with either. With exit collection, adaptive sampling has a
  default minimum of 64 samples per pixel (without `--min-spp`).
- Under exit collection the job's own path cache is dropped with the note "Path cache off: exit
  collection, the default estimator, does not use it.".
- The estimator is part of the job's token. When the run's estimator differs from the one the
  job file records, the token changes, so a tilt video folder made with the other estimator is
  refused with a message that names the change: a folder made with exit collection is resumed by
  a run without `--path-cache` and `--persist-cache`, and `--restart` starts either folder
  again.
- Format 5: the stone's color zones travel in the file. `render` and `tilt-video` use them
  as written; `--material`, `--color-variant` and `--color-pattern` drop the file's zones, and
  the job's format follows.
- Format 6: the job is lit by a turned HDR map (the map's rotation, or its "Turns with the
  Camera" switch, is set); the orientation travels in the file and a reader that knows only
  format 5 refuses it. A job with an unturned map has no orientation key and keeps its format.
- Format 10: a Ray-Traced job with color zones; older readers refuse it.

- `--out` is for `render` only; `--out-dir` and `--restart` are for `tilt-video` only. Another
  command's flag is exit code 1 and names the command.
- A job file of the other kind is exit code 1: run a still with `render` and a video with
  `tilt-video`.
- The coordinator and the engines of this computer are machine settings, so they are not in
  the job: give them with the flags. `--compute remote` and `--compute both` need `--remote`.
- A tilt video queued with Compute **Remote Only** (or run with `--compute remote`) traces nothing
  on this computer: it only receives and saves the frames and encodes the video. If the remote
  is missing or drops, the run stops with an error (exit code 5) rather than tracing locally;
  run it again and it continues from the frames already written.
- `--local gpu` and `--local cpu+gpu` need a build with the `gpu` feature
  (`cargo build -p pleochroma-cli --features gpu`). Without it every choice renders on the
  processor, and a note on standard error says so.
  A build with the `gpu` feature keeps the graphics card's compiled shaders in the `pleochroma`
  folder of your user cache folder (the folder the desktop app and the worker use), so only the
  first GPU render pays for compiling them; the cache only speeds up the start.
- Adaptive sampling is an optional build feature, off by default:
  `cargo build -p pleochroma-cli --features adaptive-sampling` adds `--adaptive`,
  `--target-noise`, `--min-spp`, `--noise-metric` and `--gpu-convergence` (see `render --help`
  of such a build). Without it those flags are unknown words (exit code 1), the help pages name
  none of them, and a job whose own `accel.adaptive` asks for it renders at the job's samples per
  pixel, with the note "Adaptive sampling off: this build has no adaptive sampling." on standard
  error. Such a run can be shared with a coordinator whose build has the feature too
  (`--compute both` or `remote`).
- Relative paths in the job (the output, the HDR map) are taken against the folder of the job
  file. A still never overwrites a file: a taken name gets ` (2)`.
- A video resumes by default. Frames that this job wrote to its folder are kept and only the
  missing ones are rendered, so a run that was interrupted (Ctrl+C is not trapped) continues
  where it stopped. `--restart` deletes this job's frames first.
- **Output.** Standard output is one line, the path written: the PNG, the MP4 or GIF, or the
  frame folder when no video could be made. Standard error carries the progress and the
  estimated time left, then `wrote PATH`. On a terminal it is one rewritten line; otherwise a
  still prints a line per 10 percent and a video a line per finished frame
  (`tilt-video: frame 37 of 181 done, about 12 min left`). `--quiet` turns the progress lines
  off, never the notes and errors.
- **Exit codes.** 0 done; 1 the command line is wrong; 2 the job file cannot be used (not a job
  file, a newer format, invalid values, an HDR map that is missing or changed, a frame folder
  that belongs to another job); 3 a file could not be read or written; 5 the render failed or
  was stopped (no reachable coordinator, a remote failure, a frame failure).
- **Scripts.** The app's Render Jobs window exports the unfinished jobs as `run-render-jobs.ps1`
  and `run-render-jobs.sh` beside a `jobs` folder of job files. The scripts call
  `pleochroma-cli render` and `pleochroma-cli tilt-video` once per job, with `--local` and
  `--compute`, and with `--remote` and `--cert-dir` when a coordinator is set at the top of the
  script. Set `PLEOCHROMA_CLI` to the program's full path when it is not on the `PATH`.

The binary links the desktop app's library, so it is larger than the other commands need, but
it never opens a window.

## Differences from the desktop editor

- `retarget` applies only a Valid result, and so does the dialog: an Invalid or an
  **Unchecked** change is refused, with the same verdict line. The gate has no stone to
  apply to an Unchecked change, so the CLI refuses it too. Two options are the dialog's and differ in their default: the girdle allowance is
  on in the dialog and `--girdle-allowance` turns it on here.
- A design with concave tiers (grooves and dimples) is scored as the stone with its tools, as
  the desktop's Compare window, Optimize, Retarget and Angle Sweep do: `metrics`, `validate`,
  `sweep`, `optimize` and `retarget` see the tools in the optics, and the volume (`metrics`'
  Volume over width cubed and yield, `sweep`'s yield, `optimize`'s yield loss) is the carved
  volume. The widths, heights and the table are the flat stone's. A design without concave tiers
  is measured as a flat stone, with no tools in the optics.
- `optimize --out` writes nothing, and still exits 0, when the search found no candidate better
  than the design as it is.
- `optimize --preset` has the seven presets of the Optimize tab and no `lively`: the tab's Lively
  objective, which adds the pattern term, is not on the command line. `explore` never changes the
  design; the editor's Apply, Save as Variant and Keep as Trial have no counterpart except
  `--write-designs`.
- `solve --out`, `export` and `metrics` refuse a design that does not close (exit code 2).
  `validate` instead reports a design that does not solve as a Problem (exit code 4).
- `--vary-anchored` is switched on automatically when every tier is pinned, as in the tab.
- `.asc` is written from the editor's export, with the formats writer, so it has the
  CRLF line ends the desktop's Export writes, and the cutting-sheet HTML by the shared document
  builder. The desktop's Export additionally stamps library-entry footnotes, which a headless
  run has no entry for.
- `sweep --csv` writes the editor's CSV, with its CRLF line ends.
- `.gcs` is written from the same cutting instructions as `.asc`, to the published Gem Cut Studio
  1.1 file description (manual pp. 58-61). The tests read a written file back to the same tiers,
  angles, names and index positions. Frosted tiers and facets are kept; a concave tier is written
  as footnotes only, because the format has no record for it.

## Library use

The binary is a thin shell around the `pleochroma_cli` library. `run_command_line(&[String])`
is pure and returns an `Outcome` (`stdout`, `stderr`, the files the command wants written, the
exit code); `run` is the same and then writes the files. Both are what the tests call.
`render` and `tilt-video` are the exception: they write their pictures themselves and stream
their progress (`run` to standard error, `run_command_line` into the start of `Outcome::stderr`).
A command line with several designs is one `Outcome` too: the reports together, the files of the
designs that worked, and the first failure's exit code. `census` takes its designs itself
(`--templates`, `--fixtures`, files, `--db`), so it is not a batch; it streams one progress line
per design to standard error through `dispatch_streaming`.

## Licenses

`pleochroma-cli --licenses` prints the license of this program and the SIL Open Font License of the Noto Sans font that draws the text in pictures; the font license is also the file `crates/pleochroma-text/fonts/OFL.txt`.

## Tests

```
cargo test -p pleochroma-cli
```

The tests run the commands in-process on built-in designs and on files in the system's
temporary folder. They need no GPU and no library file. The render job tests render 16 by 16
pictures on the processor.

The adaptive sampling tests compile only with `--features adaptive-sampling` (they also run
with `--all-features`); a build without it has its own tests for the unknown flags, the help
pages and the note.

