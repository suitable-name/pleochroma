//! GUI-free faceting-design editor logic for Pleochroma's editing front ends, such
//! as the desktop editor (`apps/pleochroma-cut`) and the wasm web app
//! (`apps/pleochroma-web`), so every front end edits, validates, formats and exports
//! a design identically -- see this crate's README for the full picture.
//!
//! - [`adoption`]: how far each tier's meet lands from the depth it was pinned to when
//!   Adopt switches it to the meet its file stated.
//! - [`angle_range`]: the default angle span the editor's range controls start with --
//!   five degrees either side of the current angle, kept between half a degree and 89.5
//!   degrees from flat.
//! - [`baseline_view`]: the Baseline's shared rules -- the strip's label, figure cells,
//!   figures card and sentences, and the book of the figures: the install, feed, tilt and
//!   scoring-order rules, the debounce, the stale grace and the note hold, with every time
//!   a caller-supplied millisecond value.
//! - [`color_pattern`]: the Color Pattern window's shared rules and window-free pictures for
//!   every front end -- the pattern edits, the color forms by the material's rank, the layer
//!   order and hidden zones, the undo stack on a caller-supplied clock, the built-in presets
//!   and preset rules, the stone's own color per direction, the typical patterns' color
//!   solve, the color variants that fit the host, the swatches and solve cache, the slice,
//!   rod and thumbnail pictures with their handles, the stone outline from the supplied
//!   facet planes, the picker plane and hue strip, the zone shapes and the window texts.
//! - [`commands`]: the command palette's shared core -- the fuzzy search and recent list,
//!   what a command is and when its requirements hold, the plain snapshot of the window
//!   the checks read, the rows a palette lists and the sentence for a blocked command.
//! - [`compare_view`]: the compare window's shared, toolkit-free logic -- the two solved
//!   sides and their shared orbit pose, the status line, the settle rules and the frame
//!   book, the difference overlay, the optical figures strip with its tilt and pattern run
//!   states and pattern maps, the reference picker and the pure frame sizes and style.
//! - [`crystal_axis`]: the Crystal Axis section of the Stone tab -- the axes the stone shows,
//!   the section's presets and note, and every edit its controls make, for every front end.
//! - [`cut_sheet`]: the printable cutting sheet as a self-contained HTML string or PDF
//!   bytes, and the standalone 2D faceting diagram as PNG bytes or vector views.
//! - [`cutting_mode`]: the cutting instructions as one page per step -- the steps in sheet
//!   order with a stable key and a values fingerprint each, the done marks and index ticks
//!   (a mark whose step changed since reads "changed", not "done"), the page texts and the
//!   index wheel with a step's indices marked.
//! - [`deep_solve`]: Deep Solve presentation -- whether it is available for a design and
//!   its printed proportions, and the verdicts, stale status and per-tier mast diagnostics
//!   it formats. Callers run and cancel the solve.
//! - [`edit_error_text`]: editor wording for edit refusals -- every tier position counts
//!   from one, an existing tier is named as the tier table names it, and the typed error
//!   stays as returned for inspection.
//! - [`edit_intent`]: edits queued by a caller between refreshes; compatible edits
//!   coalesce into one pending edit, and the caller chooses when to drain it.
//! - [`embedded_material`]: the custom material a design file carries for its design -- the
//!   selection name it takes, the material built from it, its export under the file's name and
//!   the data a library material gives a file.
//! - [`explore_view`]: Design Paths view data -- the run form and estimate line, the
//!   weakness rows and path cards, the figure rows and sheet changes, applying a path as
//!   one undoable edit, and what a Paths view keeps between runs (the form values, the
//!   progress, the run cache and the levels of Explore Further).
//! - [`figure_change`]: the crate's one table of noise bands -- how large a change of each
//!   figure must be before it counts as a real change.
//! - [`figure_limits`]: every limit on an optical figure -- the verdict's Check and Problem
//!   limits, the limits of the refractive-index range and the flags of the figure cards.
//! - [`files`]: file kinds by name and content (`.psdd` is the design file), `.gem`/`.gcs`
//!   conversion to `.asc` text, and the default save names.
//! - [`guide`]: the guided walkthrough's steps and completion predicates.
//! - [`host_readings`]: five successive results of one view, which the tests of the desktop, the
//!   browser and the phone run through (compiled for tests only).
//! - [`help`]: the user manual's Markdown block parser and the glossary's pure term
//!   functions, shared by every front end, with chapter-reference removal for a front end
//!   without the manual.
//! - [`index_offset`]: the gear index offset's label, hint and error text, and reading
//!   the offset from a field's text.
//! - [`inclusions`]: the Stone tab's Inclusions group for every front end -- its controls and
//!   their conversion to and from the design's inclusion choice, the preset choice, the
//!   material's preset rows and notes, and the silk directions overlay.
//! - [`lch_color`]: the path-aware L*C*h body-color editor's solve -- tone, saturation
//!   and hue for the stone's face-up path, swatches at other sizes, the reachability
//!   badge, and the edit that stores the result.
//! - [`live_deltas`]: every figure of the current design beside the Baseline, with its
//!   signed change and whether the change is better, worse or lost in the noise.
//! - [`loading`]: the tier, index-shorthand, preform, New Design and material-form
//!   parsers, and a design from bare `.asc` text.
//! - [`long_jobs`]: the long jobs both front ends know -- which of them may run together
//!   and what is said when one may not start.
//! - [`manipulate`]: mouse-driven direct manipulation -- the pick-frame projection, the
//!   angle/depth/index drag handles of the selected facet, the Slice tool's plane
//!   snapping, the tiers a drag drags along, and the hint and toast wording.
//! - [`material`]: the material combo, RI-source text, gear presets and remap preview.
//! - [`material_pick`]: how a material pick edits the design -- the picked material and its
//!   look (play-of-color, schiller, adularescence, milky body) switched on, or the left
//!   material's untouched look switched off, in one undo step; the named material of an
//!   explicit pick; the custom materials whose color is their zones; and whether a design is
//!   zoned (its own color pattern or a zoned material).
//! - [`material_lookup`]: the custom-over-built-in material lookup, the nearest-built-in
//!   search and the rendered material; a color pattern that cannot apply renders in the
//!   material's own color, and `with_pattern_notice` appends the reason to the open message.
//! - [`material_reference`]: the Material Reference -- the table of every material (rows,
//!   sort, filter, copy text), the gem data of one material as display text, the details
//!   page with its chart paths, and the family line and Dispersion chip text the front
//!   ends share.
//! - [`material_editor`]: the Gem Material Editor's rules shared by the desktop and browser
//!   dialogs -- the preset templates, the optics validity and Save-blocking checks, the form
//!   the dialog edits, resolving a save into a stored record and the live material, the toasts
//!   and confirmation texts, the opening prefill and the host material the color picker
//!   solves against.
//! - [`metric_deltas`]: the compare window's optical figures of two stones, the table rows
//!   beside them and a few plain sentences about what changed, with named noise thresholds
//!   so a change lost in the measurement noise reads "about the same".
//! - [`notes`]: a message with the notes that have to be added to it, and whether that makes
//!   it a warning.
//! - [`optical_view`]: Optical Diagnostics presentation logic -- the status words, the summary,
//!   hover, limitation and refusal texts, the publication rules, the pass tiles, the rock-layer
//!   pattern rules and the export refusal and companion text.
//! - [`optimize_view`]: Optimize's hint, result tables, preview design and weight parser.
//! - [`preferences`]: the preference rules every front end shares -- the interface scale
//!   choices, labels and combo mapping, and the Larger Handles scale of the Solid view's drag
//!   handles.
//! - [`printed_proportions`]: the design settings' five printed figures (Vol/W^3, L/W,
//!   C/W, P/W, H/W) from their text fields.
//! - [`rating`]: the shared lighting and wording for editor ratings -- every rating runs
//!   under the canonical grading environment, independent of caller lighting.
//! - [`raw_text`]: the design's cutting instructions as editable `.asc` text -- generating
//!   it, reading an edited copy back with line-numbered problems, merging it into the design
//!   as one undoable edit with a summary of what is lost, a plain line diff, and the "Edit as
//!   Text" dialog's live check, sentences and comparison view.
//! - [`retarget`]: "Retarget for material" proposals and their view model.
//! - [`ri_range`]: the refractive-index range a design works in, traced at its cut angles,
//!   with its low bound and calibrated high bound.
//! - [`rough_planner`]: the Rough Planner's screen logic, shared by the desktop window and
//!   the browser -- the rough base and cut forms, the plan inputs and parsers, the step and
//!   result cards with their metrics and texts, the carat and saved-plan texts, the model
//!   history, the excluded designs and library link, the hand-off to the editor, the progress
//!   bands, and the planner's 3D view core: scenes, picking, composition, the frame renderer,
//!   camera and click rules, design meshes and axis line geometry.
//! - [`scratch`]: form re-seed change detection -- which design-derived fields a refresh
//!   re-seeds and which keep a cutter's in-progress edit.
//! - [`session`]: [`EditorSession`] -- the design, its undo/redo history (nudge
//!   coalescing on caller-supplied timestamps and its boundaries), the multi-selection,
//!   the saved history state, the stable identities of history positions, the shared
//!   generation counter, and the history views, snapshots and replay.
//! - [`slider_ranges`]: the sliders beside the main number fields -- the angle ranges per
//!   side and material, the marked pavilion band over the critical angle, the "Typical"
//!   presets with their reasons, the Preform ranges, and the text a slider writes and
//!   reads back.
//! - [`snapshot`]: "Compare to snapshot"'s rows -- the tier-by-tier diff of a remembered
//!   design against the design now.
//! - [`solve_policy`]: when to solve synchronously, auto-solve eligibility, banner texts,
//!   the cancellable solve and the plane-cap diagnosis.
//! - [`solved_stone`]: the finished stone of a solved design as the tracer takes it -- facets,
//!   concave tools and finishes.
//! - [`stale`]: a design basis registry for analysis results with no other natural
//!   home, such as the Retarget proposal.
//! - [`stone_look`]: the Stone tab's look rules -- the one undoable edit its render-physics
//!   controls (Inclusions, Play-of-Color, abraded edges) commit, and no edit when nothing
//!   changed; the Girdle & Edges and Clarity changes (haze, frosted girdle, edge rounding),
//!   their "Reset This Tab" edit and the lesson events they raise; and the SIZE section's
//!   Girdle Width edit, the design's width text and its status sentence.
//! - [`stone_orientation`]: the design's own Crystal Axis applied to a material, for every
//!   scoring scene, tilt profile and swatch that traces a stone outside the live render.
//! - [`stone_preview`]: one preview request and the stone it can show -- which action owns
//!   the preview, how far the newest request has got and the notice when a design cannot be
//!   shown.
//! - [`structure_card`]: the Play-of-Color card (Schiller for labradorite) -- the controls
//!   and their conversion to and from the design's structure choice, the material's default
//!   choice, the switch-on rule, Reseed, availability and the Ray-Traced note.
//! - [`surface_finish`]: surface finish as both front ends show and edit it -- the Tier tab
//!   section, the Show Surface Finish marks and the Faceting Machine figure.
//! - [`sweep`]: "Angle Sweep" -- one tier's angle over a range, every angle solved and
//!   scored, as rows, a chart and CSV text. Native builds use scoped worker threads when
//!   multiple workers are selected and there is more than one row or cell; worker counts
//!   of 0 and 1 and wasm builds run inline.
//! - [`templates`]: the New Design template gallery -- its cards, and how a template
//!   becomes a design.
//! - [`tier_hidden`]: which values of a tier the Simple interface does not show, so the note
//!   "Some advanced settings are in use" says so when one is set.
//! - [`tier_save`]: which `Edit` a parsed tier form becomes (insert after the selection,
//!   modify in place, the depth / girdle-thickness / table-width target batch, and a
//!   relation typed into the Angle field), and the rows a relation edit moves.
//! - [`tilt_to_window`]: the words of the badge "Tilt to Window", the same in every tilt dialog.
//! - [`trials`]: the numbered list of states a cutter tried by hand, with their figures,
//!   to compare, restore or keep; session only.
//! - [`tune_view`]: the Tune view as plain data -- the order of the tiers, the small sweep of
//!   the picked tier, the chart and the texts, for the desktop and the browser.
//! - [`unapplied`]: the sentences of the forms that only their own button applies, as the
//!   unsaved-changes question names them.
//! - [`variants`]: "Open variant", Restore Trial and Design Paths' shared one undoable
//!   replacement of a design, exact to the saved authoring state, and the Variants view's
//!   store-free parts: the rows, names and compare-box entries ([`variants::rows`]), the
//!   forms ([`variants::form`]), the Compare Text diff ([`variants::diff`]), the Working From
//!   branch book ([`variants::branch`]), the design text and history step ([`variants::capture`])
//!   and the sentences and picture labels ([`variants::texts`]).
//! - [`verdict`]: the overall Good / Check / Problem verdict for the open design -- the
//!   reasons behind it with named thresholds, and a validated one-edit "Fix" for each
//!   reason where a safe tool exists (snap to the gear, remove cut-away facets, move a tier
//!   behind the one it meets, steepen a windowing pavilion about its girdle edge, add a
//!   table).
//! - [`view_model`]: plain-struct tier rows, index chips, cut-order rows,
//!   yield/proportion texts and verdicts, and the validation banner; warns and returns no
//!   rows when solved masts do not match the design's tier count.
//! - [`words`]: a sentence part with its first letter in capitals or in lower case.
//!
//! No GUI toolkit types, no clock and no filesystem anywhere in this crate, and no threads
//! of its own except the angle sweep's worker threads; the tilt measurement uses
//! pleochroma's scoped workers, which are an inline loop in a `wasm32-unknown-unknown`
//! build, so it links unchanged into that build. Each UI maps the plain structs to its own
//! row types, and supplies its own clock and threads (or Workers).

pub mod adoption;
pub mod angle_range;
pub mod baseline_view;
pub(crate) mod best_marks;
pub mod color_pattern;
pub mod commands;
pub mod compare_view;
mod comparison;
pub mod crystal_axis;
pub mod cut_sheet;
pub mod cutting_mode;
pub mod deep_solve;
pub(crate) mod depth_rule;
pub mod edit_error_text;
pub mod edit_intent;
pub mod embedded_material;
pub mod explore_view;
pub mod figure_change;
pub mod figure_limits;
pub mod files;
#[cfg(test)]
mod fire_percent_tests;
pub mod guide;
pub mod help;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod host_readings;
pub mod inclusions;
pub mod index_offset;
pub mod lch_color;
pub mod live_deltas;
pub mod loading;
pub mod long_jobs;
pub mod manipulate;
pub mod material;
pub mod material_editor;
pub mod material_lookup;
pub mod material_pick;
pub mod material_reference;
pub mod metric_deltas;
pub mod notes;
pub mod optical_view;
pub mod optimize_view;
pub mod preferences;
pub mod printed_proportions;
pub mod rating;
pub mod raw_text;
pub mod retarget;
pub mod ri_range;
pub mod rough_planner;
pub mod scratch;
pub mod session;
pub mod slider_ranges;
pub mod snapshot;
pub mod solve_policy;
pub mod solved_stone;
pub mod stale;
pub mod stone_look;
pub mod stone_orientation;
pub mod stone_preview;
pub mod structure_card;
pub mod surface_finish;
pub mod sweep;
pub mod templates;
#[cfg(test)]
pub(crate) mod test_support;
pub mod tier_hidden;
pub(crate) mod tier_label;
pub mod tier_save;
pub mod tilt_to_window;
#[cfg(test)]
mod tilt_window_tests;
pub mod trials;
pub mod tune_view;
pub mod unapplied;
pub mod variants;
pub mod verdict;
pub mod view_model;
pub mod words;

pub use manipulate::{
    DragStart, DragValue, FacetFrame, HandleKind, HandleLayout, ScreenPoint, ScreenSize, SliceSide,
    SnapMode, SnappedFacet,
};
pub use session::{
    AngleStop, DesignWatch, EditChange, EditorSession, HistoryDesignId, HistoryEntryRef,
    HistorySnapshot, JumpFailure, JumpOutcome, NudgeOutcome, NudgeStop, PinOutcome, ResultBasis,
    SavePoint, basis_is_stale, nudge_stop_message,
};
pub use tier_label::{shown_tier_name, shown_tier_names};
