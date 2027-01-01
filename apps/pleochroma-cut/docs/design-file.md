# The `.psdd` Design File

This page is for developers. A `.psdd` file is UTF-8 text in TOML, and the source of truth
for its layout is `crates/pleochroma-formats/src/native/design/schema.rs`. The first two
keys are `format` and `version`, so a program can judge a file from them.

## File Versions

A file states the lowest version its content needs (`needed_version`). A program refuses a
file whose version is above what it reads, before it looks at any other key.

| Version | Written when |
|---------|--------------|
| 1 | none of the following |
| 2 | the design has concave tiers |
| 3 | an angle follows a relation |
| 4 | the preform is a set of planes |
| 5 | a meet point was picked |
| 6 | a target is a share of the width, or a center point |

The highest need decides. An optional key does not raise the version: a program that does
not know it keeps it and writes it back.

## Optional Tables and Keys

- **Descriptive metadata** (the `[meta]` table): a stable id, the title, the designer and
  the designer/citation line, where the design was published and the source's own design
  id, shape and shape category, competition label, the names of its PDF and `.gem` file,
  notes, tags, license and copyright text, the creation and last-save times, and the
  ignored and excluded-from-the-Rough-Planner marks. Text fields are written only when set.
  Three keys belong to the RI range: `ri_min` and `ri_max`, the typed or stated range, and
  `ri_range_source`, which says whose statement it is (`designer`) or that the design asks
  for the Pleochroma estimate (`estimate`). They are written only when the field is not
  Off, and the estimate is never stored as a number.
- **Stone render effects** (the `[render_effects]` table): inclusion haze
  (`inclusion_sigma_s`), crystal-axis orientation (`c_axis_override_enabled`,
  `c_axis_tilt_deg`, `c_axis_azimuth_deg`, and `c_axis_second_azimuth_deg` only when a
  Second Axis is set), frosted girdle (`girdle_frosted`) and edge rounding
  (`edge_rounding_radius`). The girdle width is the top-level key `girdle_diameter_mm`. The
  table is written only when at least one effect is on, and a file without it opens with
  all effects off.
- **Crystal axis plan** (the `[crystal_axis_plan]` table): the orientation rule a stone was
  planned under in the Rough Planner and the reason of an override. It is written only when
  the planner hands a stone to the editor.
- **Tier frosting** (keys of a `[[tiers]]` entry): `frosted = true` for a tier frosted as a
  whole, or `frosted_facets` with the index-wheel positions of single frosted facets. Each
  is written only when set.
- **Surface finish** (keys of a `[[tiers]]` entry and of `[render_effects]`): `surface`,
  `surface_rq_nm`, `surface_lap_deg`, `surface_aniso`, `surface_no_sweep`, `ground_alpha`
  and `surface_facets` on a tier, and `edge_abrasion_width`, `edge_abrasion_alpha` and
  `edge_abrasion_halo_rq_nm` for Abraded Edges. Each is written only when used.
- **Inclusions and play-of-color** (the `[render_effects.inclusions]` and
  `[render_effects.structure]` tables): written only when used. A custom material's
  families, structure and per-axis curves travel in its `[material.custom]` table.
- **Custom gem data** (the `[material.custom.gem_data]` table): the Mohs range, toughness
  range, cleavage, fracture, care note and source text of a custom material. It is written
  only when at least one of them is filled. A missing key reads as not recorded, and a
  value that is out of range (a Mohs figure outside 1 to 10, an unknown toughness word)
  loads as not recorded with a note instead of failing the open.
- **Attached files** (the `[[attachments]]` array): the design's PDF, the original `.gem`
  and `.asc`, the diagram image and any other file, stored byte for byte, up to 64 MiB in
  total. Each entry is written only when there is a file.

## Tier Ids, Relations, Targets and Picks

- **Tier ids.** Every `[[tiers]]` entry holds a stable `tier_id`.
- **Relations.** `angle_relation` is relation text written against tier ids, such as
  `"@3 - 2"`, so renaming a tier never breaks one. `angle_deg` holds the resulting angle
  beside it, and opening the file checks every relation against the angles.
- **Targets.** A tier's `target` is a table with a `kind`. `depth_mm`,
  `girdle_thickness_mm` and `table_width_mm` hold millimeters (`mm`).
  `girdle_thickness_ratio` and `table_width_ratio` hold a share of the stone's width
  (`ratio`, where `0.02` is 2 %). `center_point` holds no number. For example:
  `target = { kind = "girdle_thickness_ratio", ratio = 0.02 }` or
  `target = { kind = "center_point" }`.
- **Picks.** `meet_pick` holds the three facets of the picked corner, written under the
  tier as three `[[tiers.meet_pick]]` tables, each with the id of the facet's tier
  (`tier = 4`) and the index position of the facet (`at = 12.0`). A pick that does not name
  three facets, or names a tier the file does not hold, opens as no pick with a line in the
  notes shown on opening; it never stops the file from opening.
- **Refractive index.** The index the author stated is stored beside the effective one.
