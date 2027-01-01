# Calibration inputs

Which measurements feed the optical limits, display bands and Design Paths scoring.

## The file of run 3

`pleochroma-cli calibrate-precision LIBRARY --out precision.csv` writes `precision.csv`: one
row per compared figure of a design, in ascending entry id, and one row for a design that cannot
be measured.

The columns of `precision.csv` are `entry_id`, `title`, `stone_key`, `refractive_index`,
`figure_model`, `tilt_range_deg` (90 or 30 on a tilt figure, else empty), `reason` (why a design
has no comparison, else empty) and then those of `metrics --precision`: `precision_figure`,
`precision_unit`, `precision_light`, `precision_grid`, `precision_value`,
`precision_shifted_value`, `precision_abs_difference`, `precision_sample_kind`,
`precision_samples`, `precision_shifted_samples`, `precision_common_samples` and
`precision_status`. Every value is the one `metrics DESIGN --precision --tilt --pattern` prints
for that design, once with `--lighting tent`, once with `--lighting sun` and once with
`--tilt-range 30`.

## Commands

Run them in PowerShell 7 from the workspace folder, with `$library` naming the design library.
The output file must not exist. A trial run adds `--limit 3` and another file name; its closing
line says that it was limited.

```
$library = "C:\path\to\facet_diagrams.sqlite"

# Trial
cargo run --release -p pleochroma-cli -- calibrate-precision $library --limit 3 --out trial-precision.csv

# Run 3
cargo run --release -p pleochroma-cli -- calibrate-precision $library --out precision.csv
```

## Lights and grids

- `standard`: the grading tray, head shadow 16 degrees, 589.3 nm.
- Table-up views, tilt curves and range readings are read on 48 x 48 cells. Range readings are
  of a flat material.
- Pattern figures are read on 64 x 64 cells, the pattern term of a search on 40 x 40. The dark
  pocket is paired on 64 x 64 (rock of 13 poses) and on 40 x 40 (screening, 5 poses), the
  region lightness on its own 40 x 40 cells, for colored stones only (else `absent`).
- Design Paths screens candidates on 24 x 24 cells and scores the base design, the finalists and
  the Fire floor's reference stone on 48 x 48.
- `precision.csv` has one block per light and grid (`precision_light`, `precision_grid`):
  `standard`, `tent` (Light Tent) and `sun` on table-up views; tilt and pattern figures are
  read under `standard`. Display bands use only the applicable Standard rows with
  `precision_status` `compared`. The 24-cell grid is used for screening. Tent, Sun and estimated
  common-pose comparisons are diagnostic.

## Limits of `figure_limits`

The design verdict, RI range and figure-card flags use separate limits. The design limits
were selected in pairs (Check and Problem) and the RI windowing and extinction limits were
selected jointly with their margins. All of these boundaries use strict comparisons.

| Constant | Where | Figure | Value and comparison |
|---|---|---|---|
| `WINDOWING_CHECK_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up windowing | above 15 % |
| `WINDOWING_PROBLEM_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up windowing | above 28 % |
| `WINDOWING_TILT_CHECK_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | windowing at 10 degrees of tilt, flat material, mean of 8 views | above 16 % |
| `WINDOWING_TILT_PROBLEM_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | windowing at 10 degrees of tilt, flat material, mean of 8 views | above 31 % |
| `EXTINCTION_CHECK_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up extinction | above 33 % |
| `EXTINCTION_PROBLEM_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up extinction | above 53 % |
| `BRILLIANCE_CHECK_BELOW_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up brilliance | below 27 % |
| `BRILLIANCE_PROBLEM_BELOW_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up brilliance | below 12 % |
| `WINDOWING_LIMIT_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | windowing of an index, table up or tilted | above 16 % and past the margin on the same reading |
| `WINDOWING_MARGIN_POINTS` | `crates/pleochroma-editor/src/figure_limits.rs` | rise of windowing over the design's own, where windowing is over the limit | more than 8 points above the design's own reading at the same pose |
| `BRILLIANCE_MARGIN_POINTS` | `crates/pleochroma-editor/src/figure_limits.rs` | fall of tilted brilliance under the design's own | more than 8 points below the design's own tilted reading |
| `EXTINCTION_LIMIT_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | tilted extinction | above 32 % and past the tilted margin |
| `EXTINCTION_MARGIN_POINTS` | `crates/pleochroma-editor/src/figure_limits.rs` | rise of tilted extinction over the design's own, where it is over the limit | more than 10 points above the design's own tilted reading |
| `MIN_SHARE_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | pattern share named in words | by hand |
| `NEARLY_ALL_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | pattern share named in words | by hand |
| `REFLECTION_GONE_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | viewer's reflection, center | by hand |
| `WINDOWING_FLAG_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up windowing on a figure card | above 10 % |
| `EXTINCTION_FLAG_PCT` | `crates/pleochroma-editor/src/figure_limits.rs` | table-up extinction on a figure card | above 9 % |

## Display bands of `figure_change` (run 3)

For each applicable population of ordinary and half-cell-shifted readings, P95 is the
one-based rank `ceil(0.95 × n)`. For a band with several inputs, take the largest
applicable twice-P95 and round upward to the display step. Count each design once per
population. Changes at or below the band read "same".

The named CSV fields below are the ones emitted by `calibrate-precision`. The additional
complete profile and anchored Tilt measurements used to select the band are described below.

| Constant | Where | Figure | Population | Grid | Light | Display band | Unit | File | Columns | precision_figure | Run |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `BRILLIANCE_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | table-up Brilliance | paired designs | 48 | standard | 6 | percentage points | `precision.csv` | `precision_abs_difference` | `brilliance_pct` | 3 |
| `WINDOWING_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | table-up Windowing | paired designs | 48 | standard | 6 | percentage points | `precision.csv` | `precision_abs_difference` | `windowing_pct` | 3 |
| `EXTINCTION_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | table-up Extinction | paired designs | 48 | standard | 7.2 | percentage points | `precision.csv` | `precision_abs_difference` | `extinction_pct` | 3 |
| `SCINTILLATION_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | table-up Scintillation | paired designs | 48 | standard | 5.3 | score points | `precision.csv` | `precision_abs_difference` | `scintillation_pct` | 3 |
| `CONTRAST_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | table-up Contrast | paired designs | 48 | standard | 5 | score points | `precision.csv` | `precision_abs_difference` | `contrast` | 3 |
| `ASET_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | Red, Green, Blue and derived Dark | paired designs with available zones | 48 | standard | 6.8 | percentage points | `precision.csv` | `precision_value`, `precision_shifted_value` | `aset_red_pct`, `aset_green_pct`, `aset_blue_pct`, `aset_leak_pct`, `aset_lost_pct` | 3 |
| `FIRE_NOISE_FLOOR` | `crates/pleochroma-editor/src/figure_change.rs` | Fire absolute difference | all paired Fire readings | 48 | standard | 3.3 | Fire index units | `precision.csv` | `precision_abs_difference` | `fire_index` | 3 |
| `FIRE_NOISE_RELATIVE` | `crates/pleochroma-editor/src/figure_change.rs` | Fire absolute difference over ordinary value | paired Fire with positive ordinary value | 48 | standard | 0.46 | ratio | `precision.csv` | `precision_abs_difference`, `precision_value` | `fire_index` | 3 |
| `TILT_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | tilt means and fixed small-tilt Windowing (see below) | complete paired profiles and anchored readings | 48 | standard | 2.6 | percentage points | `precision.csv` | `precision_abs_difference` | `tilt_mean_brilliance_pct`, `tilt_mean_windowing_pct`, `tilt_mean_extinction_pct` | 3 |
| `PATTERN_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | displayed pattern metrics and rated Contrast | paired designs with available figures | 64 pattern, 48 Contrast | standard | 29.1 | each figure's display units | `precision.csv` | `precision_value`, `precision_shifted_value` | `contrast`, `pattern_face_lit_pct`, `pattern_face_observer_pct`, `pattern_face_static_pct`, `pattern_face_flip_pct`, `pattern_face_edge_pct`, `pattern_center_lit_pct`, `pattern_center_observer_pct`, `pattern_center_static_pct`, `pattern_center_light_mix` | 3 |
| `OPTIMIZE_PATTERN_ROW_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | four Optimize result rows with rounded endpoints | paired designs with available figures | 64 pattern, 48 Contrast | standard | 30 | whole rounded points | `precision.csv` | `precision_value`, `precision_shifted_value` | `contrast`, `pattern_center_observer_pct`, `pattern_center_static_pct`, `pattern_center_light_mix` | 3 |
| `YIELD_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | ratio of two volumes | geometric | none | none | 0.1 | percentage points | - | - | - | none |
| `SHAPE_NOISE_POINTS` | `crates/pleochroma-editor/src/figure_change.rs` | proportions of the solid | geometric | none | none | 0.2 | percentage points | - | - | - | none |

- For ASET, use `aset_red_pct`, `aset_green_pct` and `aset_blue_pct` and derive Dark by
  adding `aset_leak_pct` and `aset_lost_pct` for each phase before differencing.
- For Fire, display the plain difference. Use the larger of 3.3 Fire index units and
  46 % of the before value for its band.
- For Tilt, use the complete Standard readings for the six displayed mean ranges (15°,
  20°, 30°, 45°, 60° and 90°), including when a full profile is reused. Include fixed
  Windowing readings at 5°, 10°, 15° and 20°.
- For Pattern, compare percentages in points, direction spread in degrees, and center
  light mix after scaling from 0–1 to 0–100. The Trials pattern group also uses rated
  table-up Contrast. For the Optimize result, round each endpoint to whole points before
  differencing rated Contrast, center viewer reflection, center static area and center
  light mix. The search itself reads a 40-cell grid.

## Design Paths (`crates/pleochroma-cut-core/src/explore`)

The Design Paths small-tilt detector requires table-up Windowing below 15 % and at least one
reading at 5°, 10° or 15° reaching 16 %. Its severity scale is 15 points independently of
the cutoff. The Optimize small-tilt contribution uses the tilted part of this test. The 20°
reading is reported for comparison. Other Design Paths rows below describe separate scoring
inputs and differences.

| Constant | Where | Figure | Population | Grid | Light | Flags | Unit | File | Columns | precision_figure | Run |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `S5_TABLE_UP_LIMIT_PCT` | `sense/thresholds.rs` | copy of `WINDOWING_CHECK_PCT` | as the copied limit | 24 screening, 48 final | standard | below 15 | percent | - | - | - | none |
| `S5_TILT_LIMIT_PCT` | `sense/thresholds.rs` | copy of `WINDOWING_TILT_CHECK_PCT`, read at 5, 10 and 15 degrees | as the copied limit | 24 screening, 48 final | standard | reaches 16 | percent | - | - | - | none |
| `S6_MIN_POCKET_PCT` | `sense.rs` | dark pocket | compared rows of all designs | 64 final, 40 screening | standard | >= | percent | `precision.csv` | `precision_abs_difference`, `precision_value` | `pattern_dark_pocket_pct` | 3 |
| `S6_SEVERITY_SCALE_PCT` | `sense.rs` | dark pocket | compared rows of all designs | 64 final, 40 screening | standard | severity scale | points | `precision.csv` | `precision_abs_difference`, `precision_value` | `pattern_dark_pocket_pct` | 3 |
| `S7_CONTRAST_FLOOR` | `sense.rs` | Contrast | compared rows of all designs | 24 screening, 48 final | standard | < | score | `precision.csv` | `precision_abs_difference`, `precision_value` | `contrast` | 3 |
| `S8_FIRE_FRACTION` | `sense.rs` | Fire against the reference stone's: screening reads 24, the floor 48 | compared rows of all designs | 24 candidate, 48 reference | standard | < fraction of the reference | ratio | `precision.csv` | `precision_abs_difference`, `precision_value` | `fire_index` | 3 |
| `S12_LIGHTNESS_STEP` | `sense.rs` | region lightness | compared rows of colored stones | 40 | standard | > | L* points | `precision.csv` | `precision_abs_difference`, `precision_value` | `pattern_center_lightness`, `pattern_mid_lightness`, `pattern_rim_lightness` | 3 |
| `S12_SEVERITY_SCALE` | `sense.rs` | region lightness | compared rows of colored stones | 40 | standard | severity scale | L* points | `precision.csv` | `precision_abs_difference`, `precision_value` | `pattern_center_lightness`, `pattern_mid_lightness`, `pattern_rim_lightness` | 3 |
| `TABLE_UP_BRILLIANCE_FREE_BAND` | `utility.rs` | change of table-up brilliance | compared rows of all designs | 24 screening, 48 final | standard | costs above | points | `precision.csv` | `precision_abs_difference` | `brilliance_pct` | 3 |
| `TABLE_UP_BRILLIANCE_SCALE` | `utility.rs` | change of table-up brilliance | compared rows of all designs | 24 screening, 48 final | standard | one unit of cost | points | `precision.csv` | `precision_abs_difference` | `brilliance_pct` | 3 |
| `TABLE_UP_WINDOWING_FREE_BAND` | `utility.rs` | change of table-up windowing | compared rows of all designs | 24 screening, 48 final | standard | costs above | points | `precision.csv` | `precision_abs_difference` | `windowing_pct` | 3 |
| `TABLE_UP_WINDOWING_SCALE` | `utility.rs` | change of table-up windowing | compared rows of all designs | 24 screening, 48 final | standard | one unit of cost | points | `precision.csv` | `precision_abs_difference` | `windowing_pct` | 3 |
| `RATED_TILT_BRILLIANCE_FREE_BAND` | `utility.rs` | change of the rated tilt brilliance | compared rows of all designs, `tilt_range_deg` 30 | 24 screening, 48 final | standard | costs above | points | `precision.csv` | `precision_abs_difference` | `tilt_mean_brilliance_pct` | 3 |
| `RATED_TILT_BRILLIANCE_SCALE` | `utility.rs` | change of the rated tilt brilliance | compared rows of all designs, `tilt_range_deg` 30 | 24 screening, 48 final | standard | one unit of cost | points | `precision.csv` | `precision_abs_difference` | `tilt_mean_brilliance_pct` | 3 |
| `RATED_TILT_WINDOWING_FREE_BAND` | `utility.rs` | change of the rated tilt windowing | compared rows of all designs, `tilt_range_deg` 30 | 24 screening, 48 final | standard | costs above | points | `precision.csv` | `precision_abs_difference` | `tilt_mean_windowing_pct` | 3 |
| `RATED_TILT_WINDOWING_SCALE` | `utility.rs` | change of the rated tilt windowing | compared rows of all designs, `tilt_range_deg` 30 | 24 screening, 48 final | standard | one unit of cost | points | `precision.csv` | `precision_abs_difference` | `tilt_mean_windowing_pct` | 3 |
