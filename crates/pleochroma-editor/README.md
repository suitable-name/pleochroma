# pleochroma-editor

GUI-free faceting-design editor logic for Pleochroma's editing front ends, including
the desktop editor (`apps/pleochroma-cut`) and the wasm web app (`apps/pleochroma-web`).

`pleochroma-editor` is everything the CAD editor decides that is not UI glue: how an
edit, undo, redo or angle nudge changes a design; how the tier table, yield figures,
proportion verdicts and validation banner read; how a form's text parses into an
edit; what a Retarget proposal or a cutting sheet contains; and when a solve should
run. Every front end calls into it, so the same input gives the same design, the same
rows and the same bytes. The crate builds for native targets and `wasm32-unknown-unknown`.

## Modules

- **`adoption`** — how far each tier's meet lands from the depth it was pinned to when
  Adopt switches it to the meet its file stated.
- **`angle_range`** — the default angle span an editor range control starts with: five
  degrees either side of the tier's current angle, kept between half a degree and 89.5
  degrees from flat; Optimize's angle ranges and the Sweep dialog share the rule.
- **`baseline_view`** — the Baseline's shared rules: the strip's label with its age, figure
  cells, figures card, origin words and sentences, and `BaselineBook`, the rule of the
  Baseline figures — which scoring job comes next, the feed and tilt rules, the debounce,
  the stale grace and the note hold, with every time a caller-supplied millisecond value.
- **`color_pattern`** — the Color Pattern window's shared rules and window-free pictures for
  every front end: the pattern edits, the color forms by the material's rank, the layer order
  and hidden zones, the undo stack on a caller-supplied clock, the built-in presets and preset
  rules, the stone's own color per direction, the typical patterns' color solve, the color
  variants that fit the host, the swatches and solve cache, the slice, rod and thumbnail
  pictures with their handles, the stone outline from the supplied facet planes, the picker
  plane and hue strip, the zone shapes, the window texts and the Color Pattern section's state
  (which of its looks the Material Editor shows); each front end keeps its own window glue.
- **`commands`** — the command palette's shared core: the fuzzy search and the session's
  recent commands, what a command is and the plain-words check of its requirements, the
  snapshot of the window those checks read, the rows a palette lists and the sentence for
  a blocked command; each front end keeps its own command table and wiring.
- **`compare_view`** — the compare window's shared, toolkit-free logic: the two solved
  sides and their shared orbit pose, the status line, the settle rules and the frame book
  that drops stale renders, the difference overlay, the optical figures strip with its
  tilt and pattern run states and pattern maps, the reference picker, and the pure frame
  sizes and solid style.
- **`crystal_axis`** — the Crystal Axis section of the Stone tab for every front end: the
  axes the stone shows, the section's state with its presets and note, and the edits the
  controls make as pure functions of the design's stone render effects.
- **`cut_sheet`** — the printable cutting sheet as a self-contained HTML string or PDF
  bytes, and the standalone 2D faceting diagram as PNG bytes or vector views (all in
  memory; the caller writes the bytes and supplies any export date as text).
- **`cutting_mode`** — the cutting instructions as one page per step: the steps in
  sheet order with a stable key and values fingerprint, done marks and index ticks,
  page texts and the index wheel.
- **`deep_solve`** — Deep Solve presentation without execution: whether Deep Solve is
  available for a design and its printed proportions, and the verdicts, stale status
  and per-tier mast diagnostics it formats. Callers run and cancel the solve.
- **`edit_error_text`** — editor wording for edit refusals: tier positions count from
  one, an existing tier is named as the tier table names it, and the typed error stays
  as returned for inspection.
- **`edit_intent`** — edits queued by a caller between refreshes; compatible edits
  coalesce into one pending edit, and the caller chooses when to drain it.
- **`embedded_material`** — the custom material a design file carries for its design: the
  selection name it takes, the material built from it, its export under the file's name and
  the data a library material gives a file.
- **`explore_view`** — Design Paths view data: the run form and estimate line, the
  weakness rows and path cards, the figure rows and sheet changes, applying a path as one
  undoable edit, and what a Paths view keeps between runs (the form values, the progress,
  the run cache and the levels of Explore Further).
- **`figure_change`** — the crate's one table of noise bands (how large a change of
  each figure must be to count as a real change) and its one signed change text.
- **`figure_limits`** — every limit on an optical figure: the verdict's Check and Problem
  limits, the limits of the refractive-index range and the flags of the figure cards.
- **`files`** — file kinds by name and content (`.psdd` is the design file), `.gem` and
  `.gcs` conversion to `.asc` text, and the default save names.
- **`guide`** — the guided walkthrough's steps and completion predicates.
- **`help`** — the user manual's Markdown block parser and the glossary's pure term
  functions, shared by every front end, with chapter-reference removal for a front end
  without the manual.
- **`host_readings`** — five successive results of one view, which the tests of the desktop,
  the browser and the phone run through (compiled for tests only).
- **`index_offset`** — the gear index offset's label, hint and error text, and
  reading the offset from a field's text.
- **`inclusions`** — the Stone tab's Inclusions group for every front end: the controls and
  their conversion to and from the design's inclusion choice, the preset choice, the
  material's preset rows and notes, and the silk directions overlay.
- **`lch_color`** — the path-aware L*C*h body-color editor's solve: tone, saturation
  and hue for the stone's face-up path, swatches at other sizes and at the stone's own
  width (captioned with that width), the reachability badge, the slider seed of a
  stored color at the stone's width, and the edit that stores the result.
- **`live_deltas`** — every figure of the current design beside the Baseline, with its
  signed change and whether it is better, worse or within the noise threshold.
- **`loading`** — the tier form (including the `start:step:stop` and `base xN` index
  shorthands), preform, New Design and material forms, the RI-preservation rule, and
  a design from bare `.asc` text.
- **`long_jobs`** — the long jobs both front ends know, which of them may run together
  and what is said when one may not start.
- **`manipulate`** — the GUI-free math of mouse-driven editing: the pick-frame camera
  projection, the angle/depth/index drag handles of the selected facet
  (`handle_layout`, `hit_test`, `drag_value`, one undo step per drag through
  `EditorSession::{set_tier_angle, pin_tier_mast, rotate_tier_indices}`), the tiers a
  drag drags along, the Slice tool's plane snapping (`slice_normal`, `snap_to_gear`,
  `slice_tier`), pick mode's corner rings (`meet_pick`) and state machine (`pick_mode`),
  and the hint and toast wording front ends share.
- **`material`** — the material combo, RI-source text, gear presets and the gear-remap
  preview, and the keyed color entries with their swatches and across colors.
- **`material_pick`** — how a material pick edits the design: the picked material and its
  look (play-of-color, schiller, adularescence, milky body) switched on, or the left
  material's untouched look switched off, in one undo step; the named material of an
  explicit pick; the custom materials whose color is their zones; and whether a design is
  zoned (its own color pattern or a zoned material).
- **`material_lookup`** — the custom-over-built-in material lookup, the
  nearest-built-in search and the rendered material; a stone's color pattern that
  cannot be applied renders the material's own color, and `with_pattern_notice`
  appends the reason to the open message.
- **`material_reference`** — the Material Reference table (rows, sort, filter, copy
  text), the gem data of one material as display text, its details page with chart
  paths, and the family line and Dispersion chip text the front ends share.
- **`material_editor`** — the Gem Material Editor's rules shared by the desktop and
  browser dialogs: the preset templates, the optics validity and Save-blocking checks,
  the form a dialog edits, resolving a save into the stored material record and the live
  material, the toasts and confirmation texts, the opening prefill and unsaved-changes
  baseline, and the host material the color picker solves against.
- **`metric_deltas`** — the compare window's optical figures of two stones, the table
  rows beside them, a few plain sentences about what changed, and the named noise
  thresholds under which a change reads "about the same".
- **`notes`** — a message with the notes that have to be added to it, joined the same way
  in every front end, and whether that makes it a warning.
- **`optical_view`** — Optical Diagnostics presentation logic: the status words, the
  summary, hover, limitation and refusal texts, the publication rules, the pass tiles, the
  rock-layer pattern rules and the export refusal and companion text.
- **`optimize_view`** — Optimize's hint, result tables, preview design and weight
  parser.
- **`preferences`** — the shared editor preferences: the Larger Handles scale of the Solid
  view's drag handles (`LARGE_HANDLE_SCALE`, `handle_scale`).
- **`printed_proportions`** — the design settings' five printed figures (Vol/W^3,
  L/W, C/W, P/W, H/W) from their text fields.
- **`rating`** — the shared lighting and wording for editor ratings: every rating runs
  under the canonical grading environment, independent of caller lighting.
- **`raw_text`** — the design's cutting instructions as editable `.asc` text:
  generating it, reading an edited copy back with line-numbered problems, merging it
  into the design as one undoable edit with a summary of what is lost, a plain line
  diff, and the "Edit as Text" dialog's live check, sentences and comparison view.
- **`retarget`** — "Retarget for material" proposals and their view model.
- **`ri_range`** — the refractive-index range a design works in, traced at its cut
  angles, with its low bound and calibrated high bound.
- **`rough_planner`** — the Rough Planner's screen logic shared by the desktop window and the
  browser: the rough base and cut forms, the plan inputs and parsers, the step and result cards
  with their metrics and texts, the carat and saved-plan texts, the model history, the excluded
  designs and library link, the hand-off to the editor, the progress bands, and the planner's 3D
  view core (scenes, picking, composition, the frame renderer, camera and click rules, design
  meshes and axis line geometry).
- **`scratch`** — form re-seed change detection.
- **`session`** — `EditorSession`: the design under edit, its undo/redo history with
  nudge coalescing on caller-supplied timestamps, the multi-selection, the saved
  history state, the stable identities of history positions, the shared generation
  counter and the history views, snapshots and replay — see below.
- **`slider_ranges`** — the sliders beside the main number fields: angle ranges per
  side and material, the marked pavilion band over the critical angle, the "Typical"
  presets with their reasons, the preform ranges, and the text a slider writes and
  reads back.
- **`snapshot`** — "Compare to snapshot"'s tier-by-tier diff of a remembered design
  against the design now, and `snapshot_summary`, the one-line optical difference the
  compare dialog shows under its header.
- **`solve_policy`** — when to solve synchronously, auto-solve eligibility and
  debounce, banner texts, the cancellable solve and the plane-cap diagnosis.
- **`solved_stone`** — the finished stone of a solved design as the tracer takes it:
  facets, concave tools and finishes.
- **`stale`** — a generation-stamp registry for analysis results with no other natural
  home, such as the Retarget proposal.
- **`stone_look`** — the Stone tab's look rules: the one undoable edit its render-physics
  controls (Inclusions, Play-of-Color, abraded edges) commit, and no edit when nothing
  changed; the Girdle & Edges and Clarity changes (inclusion haze, frosted girdle, edge
  rounding), their "Reset This Tab" edit and the lesson events they raise; and the SIZE
  section's Girdle Width edit, the design's width text and its status sentence.
- **`stone_orientation`** — the design's own Crystal Axis applied to a material, for
  every scoring scene, tilt profile and swatch that traces a stone outside the live
  render.
- **`stone_preview`** — one preview request and the stone it can show: which action owns
  the preview, how far the newest request has got and the notice when a design cannot be
  shown.
- **`structure_card`** — the Play-of-Color card (Schiller for labradorite): the controls
  and their conversion to and from the design's structure choice, the material's default
  choice, the switch-on rule, Reseed, availability and the Ray-Traced note.
- **`surface_finish`** — surface finish as both front ends show and edit it: the Tier tab
  section, the Show Surface Finish marks and the Faceting Machine figure.
- **`sweep`** — "Angle Sweep": one tier's angle over a range, every angle solved and
  scored, as rows, a chart and CSV text. On native builds the sweep uses scoped
  worker threads when multiple workers are selected and there is more than one row or
  cell; worker counts of 0 and 1 run inline, and wasm builds always run sweeps inline.
- **`templates`** — the New Design template gallery: its cards, and how a template
  becomes a design.
- **`tier_hidden`** — which values of a tier the Simple interface does not show, so the
  note "Some advanced settings are in use" says so when one is set.
- **`tier_save`** — which `Edit` a parsed tier form becomes (insert after the
  selection, modify in place, the depth / girdle-thickness / table-width target
  batch).
- **`tilt_to_window`** — the words of the badge "Tilt to Window", the same in every tilt
  dialog.
- **`trials`** — the numbered list of states a cutter tried by hand, with their
  figures, to compare, restore or keep; session only. `TrialBook` holds its rules:
  automatic labels, the trial keys figures are filed under, the one-per-second
  "Record Every Change" watch, the re-score choice, pattern stamps, the action
  sentences and the pattern measure; each front end maps the view rows and figure
  groups to its own controls.
- **`tune_view`** — the Tune view as plain data: the tier list and its tuning order, the
  small sweep's plan, basis, cache, best row and plateau, the chart marks, readout and
  tier-row views, the visible figures, the Simple-interface rule, the timer values and
  the texts, shared by the desktop and the browser.
- **`unapplied`** — the sentences of the forms that only their own button applies, as the
  unsaved-changes question names them.
- **`variants`** — "Open variant", Restore Trial and Design Paths' shared one undoable
  replacement of a design, exact to the saved authoring state, and the Variants view's
  shared, store-free parts: the list rows, names and compare-box entries (`rows`), the
  save, rename, note and delete forms (`form`), the Compare Text line diff (`diff`), the
  Working From branch book (`branch`), the design text and history-step capture
  (`capture`), and the view's sentences and picture labels (`texts`).
- **`verdict`** — the overall Good / Check / Problem verdict for the open design, its
  reasons with named thresholds, and a validated one-edit "Fix" for each reason where
  a safe tool exists.
- **`view_model`** — plain structs (`TierRow`, `IndexChip`, `CuttingRow`) and the
  builders that fill them, the yield/proportion texts with their verdicts, the
  validation banner text and the cutting-instruction rows; warns and returns no rows
  when solved masts do not match the design's tier count. Each UI maps the structs to
  its own row types.
- **`words`** — a sentence part with its first letter in capitals or in lower case.

## Session

- **`EditorSession`** owns the design, undo/redo history, selections and saved
  history state. Returning to the saved revision by undo, redo or a jump reads
  clean. The shared generation counter tracks stale background results. Each
  real change advances it once, including a jump that stops partway through.
  Refusals, no-ops and save bookkeeping leave it alone.
  On success, `apply`, `apply_coalescing` and `mirror_indices` return
  `EditChange`. `undo` and `redo` return `Result<Option<EditChange>, EditError>`;
  `complete_orbit` returns `Result<Option<EditChange>, SessionEditError>`.
  Completing an orbit fills all incomplete units in one undo step. An already
  complete tier returns `Ok(None)`. A missing tier or a refused edit returns
  `SessionEditError` and leaves the session unchanged.
  Use `nudge_displayed_angles` for the
  tier table and `nudge_angles` for signed deltas, and `offset_displayed_angles`
  for a typed offset, which is always an undo step of its own. Both nudges return
  `Option<NudgeOutcome>` on success and coalesce using a caller-supplied
  `Duration` since a fixed origin. A nudge keeps the tier in its block, from
  signed zero to 90° in magnitude. Check `outcome.change` for an edit and
  `nudge_stop_message` for feedback even when the tier was already at a limit.
  `apply_optimize_outcome` returns `Result<usize, EditError>` with the changed
  tier count. The caller can discard a refused result using its diagnostic.
- **History views and snapshots.** `history_entries`, `history_entries_ref` and
  `history_revisions` read the steps oldest first, undone ones last; the borrowed view and
  the revision list copy no words. `undo_hint` and `redo_hint` name the step the next undo
  takes back or the next redo brings back, in the same forward words the History list
  shows. `design_at`, `designs_along` and `history_snapshot` work out designs at other
  positions on another thread without touching the session. A snapshot shares the
  immutable step records with the session; the first change after it takes a new list of
  those shared records, and a coalesced merge rewrites only the newest step's record.
- **History identity.** A revision changes whenever the design at its position changes: a
  new step, a branch replacing undone steps, or more nudges or drags merged into the
  newest step. It does not change on undo or redo. Eviction shifts positions and drops
  the oldest step; `is_dirty` keeps following the saved revision even after it becomes
  the base of the bounded history. Save points are bound to their document: a token
  from another document, or from one this session replaced, has no effect. Two documents
  sharing one generation counter keep separate save tokens.
- **Position identities.** `history_identities`, `history_identity_at` and
  `history_position_of` (and `identities`, `identity_at` and `position_of` on a
  `HistorySnapshot`) map positions to a `HistoryDesignId` and back. An identity combines
  the document with the step's revision; position 0 uses the history's start until a
  step is evicted and then the last evicted revision, so a retained design keeps its
  identity when positions shift. Undo and redo keep an identity; a coalesced merge or a
  new branch replaces it, and identities of another document, a dropped branch or a
  replaced merge are not found.
- **Coalescing boundary.** `apply_coalescing`, `nudge_angles`, `nudge_displayed_angles`
  and the drag entry points merge into one undo step only with the same key inside the
  history's coalescing window (measured with the caller's timestamps). A run ends on
  `end_coalesce_run`, any ordinary edit, undo, redo or jump, `mark_saved` and `save_point`.
  The session ends a run itself on a bit-identical inline-cell commit.

## Caller responsibilities

Callers manage Deep Solve execution and cancellation, other background tasks,
clocks and timers, file dialogs, filesystem access, the SQLite design library
and toolkit model updates. A front end wraps `EditorSession` for its Deep Solve
and Optimize handles and file bookkeeping, maps the plain structs to its own row
types, and writes the bytes of every export.

### Session integration

Read history through `history()` and end an interaction with `end_coalesce_run()`.
Use `is_dirty()` for save prompts and `current_generation()` for result freshness.

- Startup designs and loads start clean. Use `created_by_user()` for New or
  `mark_unsaved_without_edit()` after restoring an autosave. Replacement
  preserves the incoming document's saved state, including any unsaved
  edits, and advances the shared counter once.
- Call `mark_saved()` after a successful synchronous save. For asynchronous
  writes, capture `save_point()` alongside the exact design snapshot being
  written. Both operations end the current nudge or drag run.
- On successful completion call `mark_saved_at(token)` for that write. Drop
  the token on failure. Newer edits stay dirty and continue coalescing.
  Completion for a replaced document has no effect.
- Read relation refusal details from the returned error, or use `try_apply`
  for a typed cause. A waiting success notice survives a refusal or no-op.
  Take it with `take_relation_notice()` before the next change.
