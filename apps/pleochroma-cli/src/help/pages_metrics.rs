//! The help page of `metrics`.

pub(super) const METRICS: &str = "\
Usage: pleochroma-cli metrics <design>... [--material NAME | --ri N] [--tilt]
                              [--tilt-range DEG] [--aset-grid] [--ri-range] [--pattern]
                              [--sky NAME] [--head DEG] [--hard-head] [--precision]
                              [--json | --csv] [--lighting NAME]
                              [--out FILE | --out-dir DIR] [--db FILE]

Table-up windowing, brilliance, extinction, fire, scintillation, contrast and the zone
shares, the proportions of the stone and its yield. Every rated figure is measured under the
grading tray: an even dome of light that stays with the viewer, and a head of 16 degrees with a
soft edge. Every report names the model its figures are computed with (figure_model). The
README lists every key with its unit.

Fire is the light that comes back able to show a spectral color under a small lamp, in percent
of the light that falls on the face: from 0 to Brilliance. Scintillation is the mean swing in
lightness of a spot of the face when the stone is rocked by 3 degrees, in percent.

Three more table-up figures are for comparison and feed no score: Fire not judged
(table_up_fire_unpaired_pct, percent), the light whose colors leave through different facets,
which Fire leaves out; Mean color spread (table_up_fire_spread_deg, degrees), the mean angle
between the blue and the red of the light that comes back; and Rock difference
(table_up_rock_difference, 0 to 100), how differently the face looks between two views 6
degrees apart.

Contrast (0 to 100) is Pleochroma's own measure: 100 times the mean step in lightness (CIE L*,
with white as 1) between neighboring spots, left and right or up and down, of the 48 x 48
face-up grid; only spots on the stone count. The zone shares are percentages of the stone's
face, each spot sorted by the strongest path of light through the stone there: red, green and
blue are the zones of the Contrast View (ASET-Style) lighting. Elevations are measured above
the plane across the line of sight, so the center of the view is 90 degrees (table up, that
plane is the girdle plane). Green is nominally 0 to 45 degrees, red 45 to 75 and blue 75 to 90;
the lighting blends the two edges from 43.4 to 46.6 and from 71.1 to 80.4 degrees. Zone dark is
leak plus lost. Leak: that path leaves through the pavilion, or below the plane. Lost: the spot
has no such path, or more of its light is not followed to an exit than the path carries. Only
leak corresponds to ASET leakage, and it is not the Windowing figure. The zones do not depend
on --lighting, and neither does Contrast. ASET is a registered trademark of the Gemological
Institute of America, Inc. (GIA). Pleochroma is not affiliated with or endorsed by GIA or the
American Gem Society.

With --tilt the tilt performance is averaged too: the mean over every tilt to 90 degrees on
four axes (181 angles each), the stone rocked while the light and the head stay with the
viewer (tilt_motion: rocked). It adds the tilt to window, the smallest tilt at which 10 % of
the face windows, read from the whole curves: tilt_to_window_state is crossed, never or
unavailable, and tilt_to_window_deg is empty unless the state is crossed. --tilt-range DEG
narrows the mean to the tilts up to DEG degrees from table up (15, 20, 30, 45, 60 or 90), as
the Tilt Average Range preference does for Compare and the Baseline figures; the report then
names the range in the tilt heading, and --json and --csv add it as tilt_range_deg. The command
line never reads the app's settings. Optimize, sweep and the other scoring commands always rate
all tilts to 90 degrees.

With --ri-range the stone is traced across refractive indices from 1.40 to 2.70 and the
report adds the range the design works in. It prints the table of the traced steps (the
0.05 grid and the bisection points): the index, the windowing table up, and the windowing,
brilliance and extinction at 10 degrees of tilt, each in percent, then the low bound and the
high bound, the range as a sheet states it, and the row at the design's own index. The high
bound is marked uncalibrated until its thresholds are calibrated. The trace takes about 350
pose evaluations, each in a flat material of the step's index; the design's own index (its
material, or --ri) only picks the own row. --json adds an ri_range object with the same rows
and bounds. With --csv the report is that table (a header line, the own row, then one
line per step, the bounds repeated on each line, figure_model last) instead of the one row of
figures.

With --pattern the report adds the figures of the face pattern, by region: the center, the
mid ring, the rim and the whole face. They come from one stack of 13 poses on a 64 x 64 grid
(table up, then the stone rocked 2, 4 and 6 degrees about two axes). Per region: Bright, Viewer's
reflection and Dark (shares of the cells table up), the light mix (High light, Low light,
Overhead, and Light mix from 0 to 100), Static area, Flashes when rocked, Pattern size, Sparkle,
Direction spread (degrees), Virtual facets (a count) and Overhead contrast. Face-wide it adds the
dark pocket, the windowing at 5, 10, 15 and 20 degrees of tilt, and the pattern model version.
The whole pattern report, the windowing at small tilts and the region lightness included, is
measured under the grading tray whatever --lighting says, as the app's Paths ratings are.
The pattern figures are start values until they are calibrated. The text report prints them in
their own blocks, --json adds them to figures, and --csv puts their columns before
tilt_range_deg. The tilt rows stay the --tilt means: --pattern adds no second tilt figure.
The region figures are printed for two grids, the second shifted by half a cell (keys with the
prefix pattern_grid2_), so that the sampling noise can be read off the difference. For a
colored stone it also prints the lightness (L*) of the center, the mid ring and the rim
(pattern_center_lightness, pattern_mid_lightness, pattern_rim_lightness); they are empty for a
material that does not absorb light.

Without --material or --ri the design's own material is used; a design with none is scored
as the built-in material its refractive index matches, and the report says so. When none
matches, the command stops and asks for --material or --ri.

Two girdle figures, both as a percentage of the width:
  girdle_pct_of_width       (\"Girdle thickness\") the full height of the girdle faces, from
                            their highest corner to their lowest. On a brilliant it includes
                            the scallops the break facets cut, so it reads high; it is the
                            girdle the total depth adds up with.
  girdle_line_pct_of_width  (\"Girdle line\") the thinnest thickness at the girdle line, the
                            corners where the girdle faces meet: the girdle the editor's
                            verdict and the cutting sheet read. Empty (null in JSON, n/a in
                            text) when the stone has no girdle line. It is the first of the
                            CSV columns that follow warnings.

  --material NAME   Score in this material.
  --ri N            Score in a material of this refractive index.
  --tilt            Also average the tilt performance (every tilt to 90 degrees, four axes).
                    One sweep took about 29.5 s on the 16-thread Linux reference system.
  --tilt-range DEG  With --tilt: average only the tilts up to DEG degrees (15, 20, 30, 45, 60
                    or 90; default 90).
  --ri-range        Also trace the range of refractive indices the stone works in.
  --aset-grid       Also print the lightness of every spot of the 48 x 48 grid Contrast is
                    computed from, in percent (text only). With --sky it is that sky's grid.
  --pattern         Also report the face pattern by region, the dark pocket and the windowing
                    at small tilts.
  --sky NAME        Also report the figures under this sky, as a diagnostic that moves no rated
                    figure (keys starting with sky): standard (the default, the rated dome),
                    walk-around (the dome turns with the stone), even-dome (the same light as
                    the standard, to compare other heads), fading-dome (fades toward the
                    horizon) or mid-dome (brightest at 45 degrees). With --tilt it adds the
                    curve of Brightness on each axis, beside the rated curves.
  --head DEG        With the figures of --sky: the head's angle, 0 (no head) or 3 to 88
                    (default 16). Without --sky it is the standard sky.
  --hard-head       Give that head a hard edge (even-dome, fading-dome and mid-dome only).
  --precision       Also report every figure on the grid shifted by half a cell: both values,
                    their difference, the spots or poses compared and a status, on grids of 24
                    and 48 spots across. The lights are the standard, the sky of --sky and a
                    --lighting other than grading or aset, by its own name; --tilt adds the
                    tilt means (standard and sky), --pattern its two grids. In CSV there is one
                    line per comparison, each with the whole row of figures before it.
  --json | --csv    Print JSON, or a header line and one row, instead of text. The CSV columns
                    are the figures, those of --pattern, tilt_range_deg, the columns of the
                    figure model, those of --sky, then those of --precision.
  --lighting NAME   Another light (default grading, the grading tray): the text and JSON reports
                    add the block \"In this light\", the table-up figures as the app's view card
                    reads them under it, while every rated figure and the CSV row stay under
                    the grading tray. 100 % there is a sheet of white paper in the same light; a
                    light that gives the paper none reads \"No light in this view to measure.\"
  --out FILE        Write the report to FILE instead of printing it.
  --out-dir DIR     With several designs: write each report to DIR/<name>.txt (.json, .csv).
  --db FILE         A design library, for custom materials.

Refused with exit code 1, in these words:
  --tilt-range needs --tilt
  --aset-grid prints into the text report: leave out --json and --csv
  give one of --json and --csv, not both
  --hard-head needs --sky even-dome, fading-dome or mid-dome: the standard sky is one of this
  program's own motions, and no figure of those has a hard head edge
  with --ri-range, --csv is the table of the range: leave out --sky, --head, --hard-head and
  --precision
";
