//! The one registry of explicit scripts: guide id, step index and the action that films it.
//!
//! This table IS the dispatch (`Film::explicit_script` looks the step up here), and a constant
//! assertion at the end compares it with `pure_tables::SCRIPTED` (guide id, step, title), which the
//! unit tests and the director check against the catalogue. A step listed in one and not in the
//! other does not compile, so a row without an action and an action without a row cannot exist.

use super::{annotation_routes, pure_tables::SCRIPTED};
use crate::{director::Film, pacing, settle_rules::LibraryStep};
use pleochroma_cut::{
    EditorModel,
    harness_lessons::film_command::FilmCommand,
    harness_routes::{
        preferences::choose_diagram_view,
        solving::{history, raw_text, tuning},
    },
};
use pleochroma_editor::guide::TierEntry;
use slint::{ComponentHandle, Model};

/// What films one scripted step; the number is the step's index in its guide.
pub(super) type Action = fn(&mut Film<'_>, usize) -> Result<(), String>;

/// One scripted step.
pub(super) struct Row {
    /// The guide id.
    pub(super) id: &'static str,
    /// The step index (0-based).
    pub(super) at: usize,
    /// The action.
    pub(super) run: Run,
}

/// What a row runs.
#[derive(Clone, Copy)]
pub(super) enum Run {
    /// An action of this target.
    Film(Action),
    /// A step the library defines, which the UI harness runs too.
    Library(LibraryStep),
}

impl Row {
    const fn new(id: &'static str, at: usize, run: Action) -> Self {
        Self {
            id,
            at,
            run: Run::Film(run),
        }
    }

    const fn library(id: &'static str, at: usize, step: LibraryStep) -> Self {
        Self {
            id,
            at,
            run: Run::Library(step),
        }
    }
}

/// An action that does not need the step index: statements ending in `;`, run with the film `$f`.
macro_rules! act {
    (|$f:ident| $($body:tt)*) => {
        |$f, _step| -> Result<(), String> {
            $($body)*
            Ok(())
        }
    };
}

/// The action of the step `$n` itself (the route modules take the step index).
macro_rules! act_n {
    (|$f:ident, $n:ident| $($body:tt)*) => {
        |$f, $n| -> Result<(), String> {
            $($body)*
            Ok(())
        }
    };
}

mod viewing_actions;

use viewing_actions::MORE_ACTIONS;

/// The first half of the scripted steps (the second is [`MORE_ACTIONS`]). The reading steps hold
/// the picture while the text is read.
pub(super) const ACTIONS: &[Row] = &[
    // The tiers lessons, the command palette, the preform and the yield steps.
    Row::new("welcome-tour", 1, act!(|f| f.film_welcome_library()?;)),
    Row::new("welcome-tour", 3, act!(|f| f.film_welcome_tier()?;)),
    Row::new("welcome-tour", 5, act!(|f| f.film_welcome_viewport()?;)),
    Row::new("welcome-tour", 7, act!(|f| f.film_welcome_help()?;)),
    Row::new(
        "app-command-palette",
        0,
        act!(|f| f.film_palette_introduction()?;),
    ),
    Row::new("tiers-edit-a-tier", 4, act!(|f| f.film_add_tier_draft()?;)),
    Row::new(
        "tiers-tier-notes",
        2,
        act_n!(|f, n| annotation_routes::drive(f, n)?;),
    ),
    Row::new(
        "tiers-index-shorthands",
        0,
        act!(|f| f.film_indices_tip()?;),
    ),
    Row::new(
        "tiers-add-a-tier",
        1,
        act!(|f| f.film_girdle_by_preset(&TierEntry::add(
            "90",
            2,
            "1",
            "G1",
            "0, 12, 24, 36, 48, 60, 72, 84",
        ))?;),
    ),
    Row::new(
        "tiers-index-shorthands",
        1,
        act!(|f| f.film_girdle_by_preset(&TierEntry::add("90", 2, "1", "G1", "0:12:96"))?;),
    ),
    Row::new(
        "tiers-step-series",
        0,
        act!(|f| f.film_open_steps_panel()?;),
    ),
    Row::new(
        "tiers-step-series",
        3,
        act!(|f| f.film_undo_redo_history("Step2", 2, &["Step1", "Step2", "Step3"])?;),
    ),
    Row::new(
        "tiers-inline-angle",
        3,
        act!(|f| f.undo_redo_angle_nudges("Crown Main", 34.70, 34.50)?;),
    ),
    Row::new(
        "tiers-duplicate",
        2,
        act!(|f| f.film_undo_redo_history("Crown Main (2)", 2, &["Crown Main (2)"])?;),
    ),
    Row::new(
        "tiers-mirror-to-other-block",
        2,
        act!(|f| f.film_move_and_undo_mirror_copy()?;),
    ),
    Row::new(
        "tiers-concave-cylinder-cone",
        3,
        act!(|f| f.film_save_concave_groove_angle()?;),
    ),
    Row::new(
        "tiers-concave-sphere-disc",
        4,
        act!(|f| f.film_open_cutting_mode_briefly()?;),
    ),
    Row::new("library-rough-planner", 1, act!(|f| f.film_rough_model()?;)),
    Row::new(
        "library-filters",
        3,
        act!(|f| f.film_library_filters_put_back()?;),
    ),
    Row::new("app-command-palette", 1, act!(|f| choose_diagram_view(f)?;)),
    Row::new(
        "app-command-palette",
        2,
        act!(|f| f.explain_disabled_palette_row()?;),
    ),
    Row::new(
        "output-cutting-mode",
        2,
        act!(|f| f.film_cutting_mode_ticks_and_reset()?;),
    ),
    Row::new("new-design-walkthrough", 8, act!(|f| f.film_yield(6.5)?;)),
    Row::new("solving-yield-carat", 2, act!(|f| f.film_yield(8.0)?;)),
    // The design to adopt from is loaded from the library, as the step's actions offer: of the
    // top rows that adopt without a warning, the one whose two Adopt clicks switch the most tiers
    // (`lesson_designs::adopt`).
    Row::new(
        "tiers-adopt-imported-meets",
        0,
        act!(|f| f.open_clean_adopting_design()?;),
    ),
    // The Adopt item in the menu of the first imported row that is still pinned
    // (`open_routes.rs`).
    Row::new(
        "tiers-adopt-imported-meets",
        1,
        act!(|f| f.adopt_one_imported_tier()?;),
    ),
    Row::new(
        "tiers-adopt-imported-meets",
        2,
        act!(|f| f.film_command(FilmCommand::AdoptAll)?;),
    ),
    Row::new(
        "solving-preform",
        2,
        act_n!(|f, n| f.film_goal(n, "a rough half-width of 1.8")?;),
    ),
    Row::new(
        "tiers-pin-to-mast",
        1,
        act!(|f| f.pin_solved_depth("Upper Girdle")?;),
    ),
    Row::new("tiers-pin-to-mast", 2, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    // The linked series, arithmetic, move and relations lessons.
    Row::new(
        "tiers-linked-series",
        1,
        act!(|f| f.inline_angle("Step1", "32")?;),
    ),
    Row::new(
        "tiers-linked-series",
        3,
        act!(|f| {
            f.film_tier(&TierEntry::of("Step3").angle("=Step1+2"))?;
            let row =
                f.ui.global::<EditorModel>()
                    .get_tiers()
                    .iter()
                    .find(|row| row.name.as_str() == "Step3")
                    .ok_or("Step3 disappeared after writing its relation")?;
            let angle = row.angle_full.parse::<f64>().map_err(|_| {
                format!(
                    "Step3 has an unreadable committed angle: {:?}",
                    row.angle_full
                )
            })?;
            if !angle.is_finite()
                || (angle - 34.0).abs() > 1e-8
                || row.relation_text.as_str().trim().is_empty()
            {
                return Err(format!(
                    "Step3 relation did not commit as 34 degrees with a visible relation: angle={:?}, relation={:?}",
                    row.angle_full, row.relation_text
                ));
            }
            f.hold(pacing::RESULT_HOLD)?;
        }),
    ),
    // film_tier picks the Table row itself.
    Row::new(
        "tiers-arithmetic",
        1,
        act!(|f| f.film_tier(&TierEntry::of("Table").meets(2, "0.5-0.15"))?;),
    ),
    Row::new(
        "tiers-arithmetic",
        2,
        act!(|f| f.add_chip_facet("Crown Main", "96/16")?;),
    ),
    Row::new(
        "tiers-arithmetic",
        3,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "tiers-move",
        2,
        act!(|f| {
            f.key("Ctrl+Z")?;
            let editor = f.ui.global::<EditorModel>();
            if !pacing::wait_real(pacing::START_TIMEOUT, || {
                let rows = editor.get_tiers();
                rows.row_data(0)
                    .is_some_and(|row| row.name.as_str() == "Girdle")
                    && rows
                        .row_data(1)
                        .is_some_and(|row| row.name.as_str() == "Pavilion Main")
            }) {
                return Err(format!(
                    "Ctrl+Z did not undo the latest tier move: row0={:?}, row1={:?}",
                    editor
                        .get_tiers()
                        .row_data(0)
                        .map(|row| row.name.to_string()),
                    editor
                        .get_tiers()
                        .row_data(1)
                        .map(|row| row.name.to_string())
                ));
            }
            f.hold(pacing::RESULT_HOLD)?;
        }),
    ),
    Row::new(
        "tiers-relations",
        2,
        act!(|f| f.inline_angle("Crown Main", "36")?;),
    ),
    // The chips under Facets: the lesson teaches these controls, not a Tier form edit that lands
    // on the same indices (`chip_routes.rs`).
    Row::new(
        "tiers-facet-chips",
        0,
        act!(|f| f.add_chip_facet("Crown Main", "6")?;),
    ),
    Row::new(
        "tiers-facet-chips",
        1,
        act!(|f| f.remove_chip("Crown Main", 6.0, false)?;),
    ),
    Row::new(
        "tiers-facet-chips",
        2,
        act!(|f| f.detach_chip("Crown Main", 84.0)?;),
    ),
    Row::new(
        "tiers-facet-chips",
        3,
        act!(|f| f.remove_chip("Crown Main", 84.0, true)?;),
    ),
    Row::new(
        "tiers-facet-chips",
        4,
        act!(|f| f.rotate_chips("Crown Main", 6.0)?;),
    ),
    Row::new(
        "tiers-facet-chips",
        5,
        act!(|f| f.mirror_chips("Crown Main")?;),
    ),
    // The Quick Add buttons of the bar above the table, not a Tier form that types the same
    // values (`table_routes.rs`).
    Row::new("tiers-quick-add", 0, act!(|f| f.quick_add_tier("Girdle")?;)),
    Row::new("tiers-quick-add", 1, act!(|f| f.quick_add_tier("Table")?;)),
    Row::new("tiers-quick-add", 2, act!(|f| f.quick_add_tier("Culet")?;)),
    Row::new(
        "tiers-quick-add",
        3,
        act!(|f| f.film_quick_add_make_them_yours()?;),
    ),
    // The ANGLE cell of the table itself: a double-click and typing, the Up key, Ctrl and the
    // wheel.
    Row::new(
        "tiers-inline-angle",
        0,
        act!(|f| f.inline_angle("Pavilion Main", "41")?;),
    ),
    Row::new(
        "tiers-inline-angle",
        1,
        act!(|f| f.nudge_angle_with_keys("Crown Main", 2)?;),
    ),
    Row::new(
        "tiers-inline-angle",
        2,
        act!(|f| f.nudge_angle_with_wheel("Crown Main", -2)?;),
    ),
    Row::new(
        "tiers-step-series",
        2,
        act!(|f| f.inline_angle("Step2", "35")?;),
    ),
    Row::new(
        "tiers-duplicate",
        1,
        act!(|f| f.inline_angle("Crown Main (2)", "30")?;),
    ),
    // The Offset and Delete buttons of the bar above the table act on the whole ticked group.
    Row::new(
        "tiers-multi-select",
        1,
        act!(|f| f.offset_ticked_tiers(["Crown Main", "Pavilion Main"], 1.0)?;),
    ),
    Row::new(
        "tiers-multi-select",
        2,
        act!(|f| f.delete_ticked_tiers(["Crown Main", "Pavilion Main"])?;),
    ),
    // The Optimize, Retarget and Angle Sweep lessons.
    Row::new(
        "optimizing-deep-solve",
        1,
        act_n!(|f, n| f.film_goal(n, "DeepSolveAvailable")?;),
    ),
    Row::new(
        "optimizing-deep-solve",
        4,
        act!(|f| f.film_read_status_details()?;),
    ),
    Row::new(
        "optimizing-optimize",
        2,
        act_n!(|f, n| f.drive_event(n, "optimize_preset_chosen")?;),
    ),
    Row::new(
        "optimizing-optimize",
        3,
        act_n!(|f, n| f.drive_event(n, "optimize_ranges_opened")?;),
    ),
    Row::new(
        "optimizing-optimize",
        4,
        act_n!(|f, n| f.drive_event(n, "optimize_finished")?;),
    ),
    Row::new(
        "optimizing-optimize",
        5,
        act_n!(|f, n| f.drive_event(n, "optimize_candidate_picked")?;),
    ),
    Row::new(
        "optimizing-optimize",
        6,
        act_n!(|f, n| {
            let before = f.settlement_start();
            f.film_goal(n, "a tier with a new angle")?;
            // The new angles are in the tier table, above the Apply button's scroll position.
            f.settle_solve_and_render(before, crate::settle_rules::SettleNeed::Observe)?;
            f.scroll_dock_to_top()?;
        }),
    ),
    Row::new(
        "optimizing-optimize",
        7,
        act!(|f| {
            f.film_command(FilmCommand::Solve)?;
            f.hold(pacing::RESULT_HOLD)?;
            f.film_command(FilmCommand::Undo)?;
        }),
    ),
    Row::new(
        "optimizing-retarget-shift",
        1,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "optimizing-retarget-shift",
        2,
        act_n!(|f, n| f.film_goal(n, "Material")?;),
    ),
    Row::new(
        "optimizing-retarget-shift",
        3,
        act!(|f| f.film_command(FilmCommand::Undo)?;),
    ),
    Row::new(
        "optimizing-retarget-shift",
        4,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "optimizing-retarget-optimize",
        1,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "optimizing-retarget-optimize",
        2,
        act_n!(|f, n| f.film_goal(n, "Material")?;),
    ),
    Row::new(
        "optimizing-retarget-optimize",
        3,
        act!(|f| f.film_command(FilmCommand::Undo)?;),
    ),
    Row::new(
        "optimizing-retarget-optimize",
        4,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "optimizing-sweep",
        0,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new(
        "optimizing-sweep",
        1,
        act_n!(|f, n| f.film_goal(n, "pavilion mains moved")?;),
    ),
    Row::new("optimizing-sweep", 2, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    Row::new(
        "optimizing-sweep",
        3,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    // The history, variants, raw text, snapshot and verdict lessons.
    Row::new("solving-solve", 4, act!(|f| f.film_read_status_details()?;)),
    Row::new("solving-solve", 5, act!(|f| f.film_restore_auto_solve()?;)),
    Row::new(
        "solving-status",
        1,
        act!(|f| f.film_read_status_details()?;),
    ),
    Row::new(
        "solving-raw-text",
        3,
        act!(|f| {
            raw_text::open(f)?;
            f.hold(pacing::RESULT_HOLD)?;
            raw_text::close(f)?;
        }),
    ),
    Row::new(
        "solving-snapshot-compare",
        1,
        act!(|f| f.inline_angle("Crown Main", "36")?;),
    ),
    Row::new(
        "solving-snapshot-compare",
        4,
        act!(|f| f.film_compare_read_close()?;),
    ),
    // Steps 2 and 3 ask for the new rows of the History tab: the stage shows the Tier tab for the
    // edit, so the History tab is brought back to show the rows.
    Row::new(
        "solving-history",
        1,
        act!(|f| {
            f.inline_angle("Crown Main", "36")?;
            f.film_inspector_tab(4)?;
        }),
    ),
    Row::new(
        "solving-history",
        2,
        act!(|f| {
            f.inline_angle("Pavilion Main", "41")?;
            f.film_inspector_tab(4)?;
        }),
    ),
    Row::new("solving-history", 3, act!(|f| history::jump(f, 1)?;)),
    // The step's check reads the Crown Main angle in the tier table: bring that row up.
    Row::new(
        "solving-history",
        4,
        act!(|f| {
            history::jump(f, 0)?;
            f.film_reveal_tier("Crown Main")?;
        }),
    ),
    Row::new(
        "solving-history",
        5,
        act_n!(|f, n| f.film_goal(n, "the crown at 36 and the pavilion at 41")?;),
    ),
    Row::new("solving-history", 6, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    // The rule is shown, not read: a new edit after Undo ends the redo.
    Row::library("solving-history", 7, LibraryStep::EditAfterUndo),
    // The previous step solved; this one only opens the verdict.
    Row::new(
        "solving-verdict-fixes",
        3,
        act_n!(|f, n| f.film_goal(n, "TierExists")?;),
    ),
    Row::new(
        "solving-verdict-fixes",
        4,
        act_n!(|f, n| f.film_goal(n, "a crown index between two teeth")?;),
    ),
    // The step's first action is "Click Solve", so the verdict is current.
    Row::new(
        "solving-verdict-fixes",
        5,
        act_n!(|f, n| f.film_goal(n, "every crown index on a gear tooth")?;),
    ),
    Row::new(
        "solving-verdict-fixes",
        6,
        act!(|f| f.hold(pacing::RESULT_HOLD)?;),
    ),
    Row::new("solving-variants", 0, act!(|f| history::show_variants(f)?;)),
    Row::new(
        "solving-variants",
        1,
        act_n!(|f, n| f.drive_event(n, "variant_saved")?;),
    ),
    Row::new(
        "solving-variants",
        2,
        act!(|f| f.inline_angle("Crown Main", "38")?;),
    ),
    Row::new(
        "solving-variants",
        3,
        act_n!(|f, n| f.drive_event(n, "variant_saved")?;),
    ),
    Row::new(
        "solving-variants",
        4,
        act_n!(|f, n| f.film_goal(n, "the template's own crown and pavilion")?;),
    ),
    Row::new("solving-variants", 5, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    Row::new(
        "solving-variants",
        6,
        act_n!(|f, n| f.drive_event(n, "variants_compared")?;),
    ),
    Row::new(
        "solving-variants",
        7,
        act!(|f| {
            history::delete_variant(f, "Steeper crown")?;
            history::delete_variant(f, "Variant 1")?;
        }),
    ),
    Row::new(
        "solving-raw-text",
        0,
        act!(|f| f.film_command(FilmCommand::SetBaseline)?;),
    ),
    Row::new(
        "solving-raw-text",
        1,
        act_n!(|f, n| {
            f.drive_event(n, "raw_text_diff_shown")?;
            f.film_goal(n, "TierMatches")?;
        }),
    ),
    Row::new("solving-raw-text", 2, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    // The Two Tiers sweep, Keep Trials and Tune by Hand lessons (`harness_routes::solving`) and the
    // Watermelon Tourmaline lesson's windows.
    Row::new(
        "viewing-color-pattern",
        1,
        act_n!(|f, n| f.film_pattern_material(n)?;),
    ),
    Row::new(
        "viewing-color-pattern",
        2,
        act_n!(|f, n| f.film_pattern_watermelon(n)?;),
    ),
    Row::new(
        "optimizing-sweep-two-tiers",
        1,
        act_n!(|f, n| f.drive_event(n, "two_tier_applied")?;),
    ),
    Row::new(
        "optimizing-sweep-two-tiers",
        2,
        act!(|f| f.film_command(FilmCommand::Undo)?;),
    ),
    Row::new(
        "solving-trials",
        0,
        act_n!(|f, n| f.drive_event(n, "trial_kept")?;),
    ),
    Row::new(
        "solving-trials",
        1,
        act!(|f| f.inline_angle("Crown Main", "36")?;),
    ),
    Row::new(
        "solving-trials",
        2,
        act_n!(|f, n| f.drive_event(n, "trial_kept")?;),
    ),
    Row::new("solving-trials", 3, act!(|f| tuning::show_trials(f)?;)),
    Row::new(
        "solving-trials",
        4,
        act_n!(|f, n| f.drive_event(n, "trial_restored")?;),
    ),
    Row::new(
        "solving-trials",
        5,
        act_n!(|f, n| f.drive_event(n, "snapshot_taken")?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        0,
        act!(|f| tuning::show_tune(f)?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        1,
        act_n!(|f, n| f.film_goal(n, "the pavilion main moved")?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        2,
        act_n!(|f, n| f.drive_event(n, "tune_accepted")?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        3,
        act_n!(|f, n| f.film_goal(n, "the crown main moved")?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        4,
        act_n!(|f, n| f.drive_event(n, "tune_accepted")?;),
    ),
    Row::new(
        "optimizing-tune-by-hand",
        5,
        act!(|f| f.film_tune_show_chart()?;),
    ),
];

/// Every scripted step: the rows of [`ACTIONS`] and of [`MORE_ACTIONS`], in this order.
pub(super) fn all_actions() -> impl Iterator<Item = &'static Row> {
    ACTIONS.iter().chain(MORE_ACTIONS)
}

/// The row at `at` of the two tables joined.
const fn row_at(at: usize) -> &'static Row {
    if at < ACTIONS.len() {
        &ACTIONS[at]
    } else {
        &MORE_ACTIONS[at - ACTIONS.len()]
    }
}

/// How many rows the two tables hold together.
const ROW_COUNT: usize = ACTIONS.len() + MORE_ACTIONS.len();

/// Whether two ids are the same text (`==` on `str` is not `const`).
const fn same(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether the tables have a row for the step.
const fn has_action(id: &str, step: usize) -> bool {
    let mut at = 0;
    while at < ROW_COUNT {
        if same(row_at(at).id, id) && row_at(at).at == step {
            return true;
        }
        at += 1;
    }
    false
}

/// Whether `SCRIPTED` lists the step.
const fn is_listed(id: &str, step: usize) -> bool {
    let mut at = 0;
    while at < SCRIPTED.len() {
        if same(SCRIPTED[at].0, id) && SCRIPTED[at].1 == step {
            return true;
        }
        at += 1;
    }
    false
}

/// Whether the registry and the typed list of steps (`pure_tables::SCRIPTED`) name exactly the same
/// steps: every listed step has an action, every action is listed, and neither has a duplicate
/// (the lists are the same length, and `SCRIPTED` is checked to hold no duplicate by its tests).
const fn registry_agrees() -> bool {
    if ROW_COUNT != SCRIPTED.len() {
        return false;
    }
    let mut at = 0;
    while at < SCRIPTED.len() {
        if !has_action(SCRIPTED[at].0, SCRIPTED[at].1) {
            return false;
        }
        at += 1;
    }
    let mut at = 0;
    while at < ROW_COUNT {
        if !is_listed(row_at(at).id, row_at(at).at) {
            return false;
        }
        at += 1;
    }
    true
}

const _: () = assert!(
    registry_agrees(),
    "script_table::ACTIONS, MORE_ACTIONS and pure_tables::SCRIPTED must list the same steps"
);
