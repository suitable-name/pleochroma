//! Opening a saved plan: the model and the settings come back into the window and the
//! saved layouts are shown as they were saved, marked with what changed in the library
//! since.
//!
//! Reading the plan and checking its designs happen on a worker thread ([`prepare_open`]);
//! [`apply_opened`] then runs on the UI thread and asks for the plan's rows. When they are
//! ready, the model (one undo step) and the result list are put into the session in one step
//! ([`OpenInstall::install`]), and the window follows in a fixed order: the rows, the form
//! fields, the banner.
//!
//! Results on screen that were never saved are not replaced without asking: opening goes
//! through `guard_unsaved_results`.

use super::{
    LoadedFingerprints, RESULTS_TAB_LAYOUTS,
    atomic::PlanRow,
    format::{LoadedPlan, parse_and_validate_plan},
    library_view::DatabaseLibrary,
    read_library, reason, show_error, show_status, show_warning,
    source::SourceBinding,
    spawn_task,
    staleness::{Staleness, resolve_designs},
    stone_choices::load_stone_choices,
};
use crate::{
    RoughPlanModel,
    gui::{
        rough_colour::{
            preview::PoseOption,
            store::{PoseChoices, load_pose_choices},
        },
        rough_plan::{
            carat, editing,
            format::to_i32,
            host::Host,
            mesh_task,
            plan_color::PlanColor,
            run::{
                ListKind, PoseSnapshot, ResultsSource, RowsBasis, ShownLayouts, ShownPlan,
                guard_unsaved_results, show_layouts,
            },
            session::Session,
            settle::settle_or_answer,
        },
    },
};
use pleochroma_cut_core::rough_plan::orientation::PlanSettingsOverrides;
use pleochroma_editor::rough_planner::saved_texts::{
    PLAN_RUNNING_MESSAGE, gravity_note, recorded_designs,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// A stored plan that was read, validated and checked against the library.
pub(super) struct OpenedPlan {
    /// The plan's id in the table.
    pub(super) plan_id: i64,
    /// The plan's name in the table.
    pub(super) name: String,
    /// When the plan was stored (Unix seconds).
    pub(super) created_at: i64,
    /// The validated document.
    pub(super) plan: LoadedPlan,
    /// The state of its designs in the library.
    pub(super) staleness: Staleness,
    /// The stored row the plan was read from.
    pub(super) source_row: PlanRow,
    pub(super) source_vault: std::sync::Arc<crate::gui::vault_write::VaultIdentity>,
    /// The pose choices the color wizard stored for the plan: a different origin from
    /// the planner's own choices in `plan.overrides`.
    pub(super) wizard_poses: PoseChoices,
    /// The stored Stone Orientation of the plan.
    pub(super) wizard_option: PoseOption,
}

/// Checks the designs of `plan` against the library (worker thread).
pub(super) fn check_staleness(
    db: &Mutex<Database>,
    plan: &LoadedPlan,
) -> Result<Staleness, String> {
    resolve_designs(&DatabaseLibrary(db), &plan.designs, plan.library_id)
}

/// The warning for a stored plan whose recorded schema version is not the one its text
/// declares, if the two differ.
fn version_note(recorded: u32, declared: u32) -> Option<String> {
    (recorded != declared).then(|| {
        format!(
            "The plan's record says schema version {recorded} but its text declares version {declared}; it was read as version {declared}."
        )
    })
}

/// Reads stored plan `plan_id` and checks it (worker thread).
pub(super) fn prepare_open(db: &Mutex<Database>, plan_id: i64) -> Result<OpenedPlan, String> {
    let source_vault = {
        let database = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let identity = crate::gui::vault_write::VaultIdentity::of(&database)
            .map_err(|error| reason(&error))?;
        drop(database);
        identity
    };
    let (stored, choices, wizard_poses, best_color) = read_library(db, |library| {
        let stored = library
            .get_saved_rough_plan(plan_id)
            .map_err(|error| reason(&error))?
            .map(PlanRow::from)
            .ok_or("The saved plan was removed")?;
        let choices = load_stone_choices(library, plan_id)?;
        let wizard_poses =
            load_pose_choices(library, plan_id).map_err(|error| reason(&error))?;
        let best_color = library
            .plan_best_color(plan_id)
            .map_err(|error| reason(&error))?;
        Ok((stored, choices, wizard_poses, best_color))
    })?;
    let mut plan = parse_and_validate_plan(&stored.payload).map_err(|e| {
        format!(
            "The saved plan \"{}\" cannot be opened: {e}",
            stored.name
        )
    })?;
    plan.overrides.stones.extend(choices);
    let (poses, rich) = super::axis::split_stone_choices(&plan.overrides.stones);
    super::axis::check_stone_choices(&[], &rich, &plan.layouts)?;
    super::sections::check_poses(&poses, &plan.layouts)?;
    let mut staleness = check_staleness(db, &plan)?;
    staleness
        .warnings
        .extend(version_note(stored.version, plan.version));
    Ok(OpenedPlan {
        plan_id,
        name: stored.name.clone(),
        created_at: stored.created,
        plan,
        staleness,
        source_row: stored,
        source_vault,
        wizard_poses,
        wizard_option: if best_color {
            PoseOption::BestColour
        } else {
            PoseOption::Keep
        },
    })
}

/// Starts an open or import: refuses while a plan runs (the results would be replaced
/// under it) and returns the sequence number the answer must still match. A mesh that is
/// still being read or scaled in the background is dropped: the plan brings its own rough.
/// `plan` is the stored plan asked for, `None` for an import.
pub(super) fn begin_open(host: &Host, plan: Option<i64>) -> Option<u64> {
    if host.window.global::<RoughPlanModel>().get_running() {
        show_error(host, PLAN_RUNNING_MESSAGE);
        return None;
    }
    mesh_task::cancel(host);
    let mut session = host.session.borrow_mut();
    session.saved.open_seq += 1;
    session.saved.opening = plan;
    Some(session.saved.open_seq)
}

/// `RoughPlanModel.open_saved`: opens the plan, after asking whether to replace results
/// that were not saved.
pub(super) fn open_saved(host: &Rc<Host>, plan_id: i64) {
    if !settle_or_answer(host) {
        return;
    }
    guard_unsaved_results(host, move |host| start_open(host, plan_id));
}

/// Reads plan `plan_id` on a worker thread and shows it when it is ready.
fn start_open(host: &Rc<Host>, plan_id: i64) {
    let Some(seq) = begin_open(host, Some(plan_id)) else {
        return;
    };
    show_error(host, "");
    spawn_task(
        host,
        "The saved plan could not be opened",
        move |db| prepare_open(db, plan_id),
        move |host, result| finish_open(host, seq, result),
    );
}

/// The UI-thread end of an open.
pub(super) fn finish_open(host: &Rc<Host>, seq: u64, result: Result<OpenedPlan, String>) {
    if host.session.borrow().saved.open_seq != seq {
        return;
    }
    // A plan may have been started while the file was being read; its results must not be
    // replaced under it.
    if host.window.global::<RoughPlanModel>().get_running() {
        show_error(host, PLAN_RUNNING_MESSAGE);
        return;
    }
    match result {
        Ok(opened) => apply_opened(host, seq, opened),
        Err(message) => show_error(host, &message),
    }
}

/// `value` in the shortest text that reads back as the same number ("0.3", "12"), so that
/// planning again from the form reproduces the numbers the plan was made with.
fn fmt_exact(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

/// Puts the weighed carat of a plan being opened into the carat field through `session`
/// and returns the text written there: the plan's weighed carat in
/// the shortest exact text, or an empty field when it had none. The window calculated
/// neither text, so the display mark of the previous model is dropped with the open
/// ([`carat::mark_field`]): a saved weighing stays a weighing even when it reads the same
/// as the carat the previous model showed, and an empty field is never taken for one.
fn open_carat(session: &mut Session, weighed_ct: Option<f64>) -> String {
    let text = weighed_ct.map_or_else(String::new, fmt_exact);
    carat::mark_field(session, text, None)
}

/// Writes the plan's settings (both caps and the losses), weighed carat and candidate source
/// into the form, and picks its material. Returns the notes: the material is not in the list, or
/// its specific gravity is not the plan's.
fn push_settings(host: &Host, plan: &LoadedPlan) -> Vec<String> {
    let model = host.window.global::<RoughPlanModel>();
    let settings = &plan.settings;
    model.set_max_designs(i32::from(settings.max_designs));
    model.set_max_stones(i32::from(settings.max_stones));
    model.set_kerf_mm(fmt_exact(settings.kerf_mm).into());
    model.set_allowance_mm(fmt_exact(settings.allowance_mm).into());
    model.set_skin_mm(fmt_exact(settings.skin_mm).into());
    model.set_min_width_mm(fmt_exact(settings.min_width_mm).into());
    let carat_text = open_carat(&mut host.session.borrow_mut(), plan.weighed_ct);
    carat::write_field(host, &carat_text, None);
    model.set_use_filter(plan.candidate_source.uses_filter());
    let found = host
        .session
        .borrow()
        .choices
        .iter()
        .enumerate()
        .find(|(_, choice)| choice.name.eq_ignore_ascii_case(&plan.material_name))
        .map(|(index, choice)| (index, choice.specific_gravity));
    match found {
        None => vec![format!(
            "The material \"{}\" is not in the material list; the form keeps the current material.",
            plan.material_name
        )],
        Some((index, listed)) => {
            model.set_material_index(to_i32(index));
            gravity_note(&plan.material_name, settings.specific_gravity, listed)
                .into_iter()
                .collect()
        }
    }
}

/// The form and saved metadata to install once the opened rows are ready.
pub(in crate::gui::rough_plan) struct OpenInstall {
    pub seq: u64,
    plan_id: i64,
    name: String,
    plan: LoadedPlan,
    notes: Vec<String>,
    row: Arc<PlanRow>,
    source_vault: Arc<crate::gui::vault_write::VaultIdentity>,
}

impl OpenInstall {
    /// Makes the opened plan the session's plan: its rough and rules and where it came from.
    /// It takes the session, not the host: nothing may sync the window between these rules and
    /// the plan's result list, which the caller stores in the same borrow.
    pub(in crate::gui::rough_plan) fn install(&self, session: &mut Session) {
        let plan = &self.plan;
        let (_, shapes) = recorded_designs(&plan.designs);
        session.history.replace_model_with(
            plan.model.clone(),
            plan.overrides.clone(),
            plan.source_frame,
        );
        session.reset_model_view();
        session.history.reset_stone_choices(&plan.overrides.stones);
        session.history.adopt_local_design_rules(&plan.overrides);
        session.after_history();
        session.saved.source = Some(SourceBinding {
            row: Arc::clone(&self.row),
            name: self.name.clone(),
            vault: Arc::clone(&self.source_vault),
            choices: plan.overrides.stones.clone(),
            model: plan.model.clone(),
        });
        session.saved.loaded = Some(LoadedFingerprints {
            plan_id: self.plan_id,
            library_id: plan.library_id,
            shapes,
        });
        session.saved.banner_due = true;
    }

    /// Tells the window about the plan [`Self::install`] put into the session: the form
    /// fields, the cut rows and the status line.
    pub(in crate::gui::rough_plan) fn show(self, host: &Rc<Host>) {
        let Self {
            plan, mut notes, ..
        } = self;
        notes.extend(push_settings(host, &plan));
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_cut(-1);
        model.set_model_error("".into());
        editing::resync(host, true);
        show_error(host, "");
        if notes.is_empty() {
            show_status(host, "");
        } else {
            show_warning(host, &notes.join(" "));
        }
    }
}

/// Asks for the opened plan's rows while the current plan remains active.
fn apply_opened(host: &Rc<Host>, seq: u64, opened: OpenedPlan) {
    show_layouts(host, opened_list(seq, opened));
}

/// The line above the layouts of an opened plan with `count` of them.
pub(super) fn saved_summary(count: usize) -> String {
    if count == 1 {
        "1 saved layout".to_owned()
    } else {
        format!("{count} saved layouts")
    }
}

/// The result list of an opened plan, with the installation that belongs to it.
pub(super) fn opened_list(seq: u64, opened: OpenedPlan) -> ShownLayouts {
    let OpenedPlan {
        plan_id,
        name,
        created_at,
        mut plan,
        staleness,
        source_row,
        source_vault,
        wizard_poses,
        wizard_option,
    } = opened;
    let poses = PoseSnapshot {
        planner: plan.overrides.clone(),
        wizard: wizard_poses,
    };
    let (titles, shapes) = recorded_designs(&plan.designs);
    let statuses = staleness.statuses;
    let layouts = std::mem::take(&mut plan.layouts);
    let shown = ShownPlan {
        base: layouts.clone(),
        basis: RowsBasis::opened(&poses),
        rows: Arc::default(),
        data: None,
        skipped: 0,
        summary: saved_summary(layouts.len()),
        layouts,
        plan_model: Some(plan.model.clone()),
        source_frame: plan.source_frame,
        plan_settings: Some(plan.settings),
        material_name: plan.material_name.clone(),
        weighed_ct: plan.weighed_ct,
        candidate_source: plan.candidate_source,
        titles,
        statuses,
        shapes,
        source: ResultsSource::Loaded {
            plan_id,
            name: name.clone(),
            created_at,
        },
        // The rules the plan was saved with are the ones its layouts were planned with,
        // unless the file records the (different) rules they were planned with.
        plan_overrides: PlanSettingsOverrides {
            stones: BTreeMap::new(),
            ..plan
                .planned_rules
                .clone()
                .unwrap_or_else(|| plan.overrides.clone())
        },
        labels: Vec::new(),
        stopped_at_limit: None,
        color: PlanColor::opened_with(poses.wizard.clone(), wizard_option),
    };
    ShownLayouts {
        plan: shown,
        poses: Some(poses),
        rows_were: None,
        kind: ListKind::Opened(Box::new(OpenInstall {
            seq,
            plan_id,
            name,
            plan,
            notes: staleness.warnings,
            row: Arc::new(source_row),
            source_vault,
        })),
    }
}

/// A plan saved into a test library and read back, as the list `show_layouts` gets for it: for
/// the tests of `run::results`, which cannot build an [`OpenInstall`]. `first_stone_pose` other
/// than 0 stores that box pose for stone 0 of layout 0. Returns the plan's id and the list.
#[cfg(test)]
pub(in crate::gui::rough_plan) fn opened_for_test(
    seq: u64,
    first_stone_pose: u8,
) -> (i64, ShownLayouts) {
    use super::tests_replace::{library_with_designs, save_fresh, stone_choice};
    let db = library_with_designs();
    let id = save_fresh(&db, "Plan B");
    if first_stone_pose != 0 {
        db.lock()
            .expect("lock")
            .set_stone_choice(id, &stone_choice(0, first_stone_pose, false, ""))
            .expect("the choice is stored");
    }
    (
        id,
        opened_list(seq, prepare_open(&db, id).expect("the saved plan opens")),
    )
}

/// Runs once the rows of an opened plan are on screen: switches the right column back to
/// the Layouts tab and shows the banner. Does nothing when other results took the place of
/// the plan's meanwhile.
pub(in crate::gui::rough_plan) fn show_loaded_banner(host: &Rc<Host>) {
    let text = {
        let mut session = host.session.borrow_mut();
        let due = std::mem::take(&mut session.saved.banner_due);
        if !due || !matches!(session.run.shown.source, ResultsSource::Loaded { .. }) {
            return;
        }
        session.run.banner()
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_results_tab(RESULTS_TAB_LAYOUTS);
    model.set_loaded_banner(text.into());
    crate::gui::tutorial_events::raise_weak(
        &host.main,
        pleochroma_editor::guide::viewing_events::ROUGH_SAVED_PLAN_OPENED,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matched_and_missing_designs_with_the_same_local_number_keep_distinct_groups() {
        use crate::gui::rough_plan::{
            format::{effective_id, group_order},
            run::DesignStatus,
        };
        let mut layout = super::super::fixtures::sample_layout();
        layout.stones[0].entry_id = 3;
        layout.stones[1].entry_id = 7;
        layout.stones[2].entry_id = 3;
        let statuses = BTreeMap::from([
            (
                3,
                DesignStatus::MatchedByTitle {
                    resolved_entry_id: 7,
                },
            ),
            (7, DesignStatus::Deleted),
        ]);
        assert_eq!(group_order(&layout), vec![(3, 2), (7, 1)]);
        assert_eq!(effective_id(&statuses, 3), Some(7));
        assert_eq!(effective_id(&statuses, 7), None);
    }

    #[test]
    fn form_numbers_are_written_so_that_they_read_back_as_the_same_number() {
        for value in [
            0.3,
            0.25,
            12.0,
            1e-7,
            0.1 + 0.2,
            49.999_999_999_9,
            0.000_123_456_789,
        ] {
            let text = fmt_exact(value);
            let back: f64 = text.parse().expect("the text is a number");
            assert_eq!(back.to_bits(), value.to_bits(), "{value} -> {text}");
        }
        assert_eq!(fmt_exact(0.3), "0.3");
        assert_eq!(fmt_exact(12.0), "12");
        assert_eq!(fmt_exact(0.0), "0");
        assert_eq!(fmt_exact(-0.0), "0", "no negative zero in the form");
    }

    #[test]
    fn a_stored_version_that_differs_from_the_text_is_noted() {
        assert_eq!(version_note(1, 1), None);
        let note = version_note(2, 1).expect("the versions differ");
        assert!(
            note.contains("version 2") && note.contains("version 1"),
            "{note}"
        );
    }

    /// Opening a saved plan whose weighed carat reads the same as
    /// the carat the previous model showed keeps the weighing a weighing: the previous
    /// model's display mark is dropped by the open write itself, so planning, the weight
    /// check and Fit to weight still see the saved weighing.
    #[test]
    fn a_saved_weighing_that_reads_like_the_previous_display_is_still_a_weighing() {
        use pleochroma_editor::rough_planner::{carat::typed_of, inputs::parse_weighed};
        // The session of the previous model, which showed "8.95" as its own carat.
        let mut session = Session {
            carat_shown: Some("8.95".to_owned()),
            ..Session::default()
        };
        let text = open_carat(&mut session, Some(8.95));
        assert_eq!(text, "8.95");
        assert_eq!(
            session.carat_shown, None,
            "the previous model's display mark is dropped with the open"
        );
        assert_eq!(
            typed_of(session.carat_shown.as_deref(), &text),
            "8.95",
            "the opened weighing is a typed weight, not the previous window's display"
        );
        assert_eq!(parse_weighed(&text), Ok(Some(8.95)));
        // An unweighed plan opens an empty field and no display mark either.
        let mut session = Session {
            carat_shown: Some("8.95".to_owned()),
            ..Session::default()
        };
        let text = open_carat(&mut session, None);
        assert_eq!(text, "");
        assert_eq!(session.carat_shown, None);
        assert_eq!(typed_of(session.carat_shown.as_deref(), &text), "");
        assert_eq!(parse_weighed(&text), Ok(None));
    }

    /// A 0.5 mm quartz cube (0.125 mm³) shows a carat of "0.00".
    /// That display is not a weighing: planning reads the form with the display mark and
    /// takes no weighed carat (no weight check, no "of weighed" yield), and reopening the
    /// saved plan that has no weighed carat keeps the field empty and unweighed.
    #[test]
    fn a_tiny_unweighed_rough_plans_and_reopens_without_a_fictitious_weighing() {
        use pleochroma_editor::rough_planner::{
            carat::{model_carat_text, typed_of},
            inputs::{FormFields, built_in_choices, check_skin, current_settings, parse_weighed},
            results::format_weighed_yield,
            texts::format_weight_check,
        };
        let mut session = Session {
            choices: built_in_choices(),
            ..Session::default()
        };
        let quartz = session
            .choices
            .iter()
            .position(|choice| choice.name == "Quartz")
            .expect("Quartz is a built-in material");
        let gravity = session.choices[quartz].specific_gravity;
        // What the window writes into the carat field for the 0.5 mm cube, and its mark.
        let display = model_carat_text(0.125, gravity);
        assert_eq!(display, "0.00");
        session.carat_shown = Some(display.clone());
        // What `FormFields::read` reads off the window: the field holds the display.
        let fields = FormFields {
            kerf_mm: "0.05".to_string(),
            allowance_mm: "0.05".to_string(),
            skin_mm: "0.00".to_string(),
            min_width_mm: "0.10".to_string(),
            weighed_ct: display.clone(),
            max_designs: 2,
            max_stones: 0,
            material_index: i32::try_from(quartz).expect("a small index"),
        };
        let (settings, material_name, weighed_ct) =
            current_settings(fields, session.carat_shown.as_deref(), &session.choices)
                .expect("the display does not block the plan");
        assert_eq!(material_name, "Quartz");
        assert_eq!(weighed_ct, None, "the display is not a weighing");
        assert!(check_skin(&settings, [0.5, 0.5, 0.5]).is_ok());
        assert_eq!(
            format_weight_check(0.125, gravity, weighed_ct),
            (String::new(), 0),
            "no weight check against the display"
        );
        assert_eq!(
            format_weighed_yield(0.0017, weighed_ct),
            "",
            "no yield 'of weighed' for an unweighed rough"
        );
        // The saved plan stores `weighed_ct` (None); reopening it writes the carat field
        // through `open_carat` (as `push_settings` does) and keeps it unweighed.
        let mut reopened = Session {
            carat_shown: Some(display),
            ..Session::default()
        };
        let text = open_carat(&mut reopened, weighed_ct);
        assert_eq!(text, "");
        assert_eq!(reopened.carat_shown, None);
        assert_eq!(typed_of(reopened.carat_shown.as_deref(), &text), "");
        assert_eq!(parse_weighed(&text), Ok(None));
    }
}
