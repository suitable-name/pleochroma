use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::{
    ExplicitChoice, SymmetryPreview, UNREADABLE_ORDER_TEXT, apply_explicit_edits, edit_refusal,
    explicit_edits, guessed_material_edit, incomplete_text,
    material_row::{MaterialRowEdit, apply_row, setup_material_row_callbacks},
    preview_ends, setup_apply_symmetry_callback, setup_material_guess_set_callback,
    symmetry_order_from_text, symmetry_preview,
};
use super::super::material_suggestion::setup_material_suggestion_accept_callback;
use crate::{
    EditorModel, SolverState, TypedDrafts, ViewportModel,
    bridge::render_thread::PlanesOwner,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::test_window::{TestWindow, round_brilliant},
            state::{EditorState, tiers_incomplete_under_proposed_symmetry},
        },
        render::material::{ExplicitApply, VIEW_FOLLOWS_DESIGN},
        solid_preview::preview_state::{NullSink, SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use pleochroma_editor::{
    material_pick::{material_pick_edit, named_material},
    structure_card::{controls_for, reseed},
};

mod custom_ri;
mod row;

/// The registered callback asks who owns the view before it touches the design.
#[test]
fn an_explicit_apply_asks_who_owns_the_picture() {
    on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window builds");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ctx = std::sync::Arc::new(std::sync::Mutex::new(
            crate::bridge::render_thread::RenderContext::default(),
        ));
        let preview = SolidPreviewState::new(std::sync::Arc::new(NullSink));
        let solved: SolidLastSolved = std::sync::Arc::new(std::sync::Mutex::new(None));
        super::setup_apply_named_material_callback(&ui, &state, &ctx, &preview, &solved);
        let kept = state.borrow().design.material.clone();
        for (owner, expected) in [
            (PlanesOwner::Job { job_id: 7 }, 3),
            (PlanesOwner::Catalogue { entry_id: 1 }, 1),
            (PlanesOwner::Editor { generation: 1 }, 1),
        ] {
            crate::gui::editor::push_viewport_owner(&ui, owner);
            let answer = ui
                .global::<EditorModel>()
                .invoke_apply_named_material("Quartz".into(), 0.0);
            assert_eq!(answer, expected, "{owner:?}");
            assert_eq!(state.borrow().design.material, kept, "{owner:?}");
        }
    });
}

/// The explicit route (Save & Apply, Use Color) cleans the look of the
/// material it leaves exactly as the combo pick does, in the same undo step, so a sapphire
/// does not keep the labradorite's schiller.
#[test]
fn explicit_material_takes_the_untouched_look_of_the_left_material_away() {
    let mut state = EditorState::fresh();
    let original_effects = state.design.render_effects;
    let mut labradorite = state.design.material.clone();
    labradorite.name = Some("Labradorite".to_string());
    state
        .apply(material_pick_edit(&state.design, labradorite))
        .expect("the pick applies");
    assert!(
        state.design.render_effects.structure.is_some(),
        "schiller on"
    );

    let edits = explicit_edits(
        &state.design,
        Some("Sapphire"),
        &pleochroma_editor::rough_planner::hand_off::PlannedStone {
            entry_id: 0,
            title: String::new(),
            preform: None,
            girdle_mm: 0.0,
            orientation: None,
            axis_plan: None,
            result_number: 0,
            stone_number: 0,
        },
    );
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert!(matches!(edits[0], Edit::SetMaterial { .. }));
    assert!(matches!(edits[1], Edit::SetRenderEffects { .. }));
    state.apply(Edit::Batch(edits)).expect("the batch applies");
    assert_eq!(state.design.material.name.as_deref(), Some("Sapphire"));
    assert_eq!(state.design.render_effects, original_effects);
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.material.name.as_deref(), Some("Labradorite"));
    assert!(state.design.render_effects.structure.is_some());
}

/// Picks the combo row labelled `name`, through the function the combo's callback calls, and
/// applies it.
fn pick(state: &mut EditorState, name: &str) {
    let options = state.material_combo_options(&[]);
    let index = options
        .iter()
        .position(|option| option == name)
        .and_then(|index| i32::try_from(index).ok())
        .expect("the combo lists the material");
    apply_row(state, &MaterialRowEdit::Material(index), &options, &[]).expect("the pick applies");
}

/// The card values of the design's play-of-color: pattern, shortest and longest color,
/// purity, coverage and seed.
fn structure_of(state: &EditorState) -> Option<(i32, f32, f32, f32, f32, String)> {
    state
        .design
        .render_effects
        .structure
        .as_ref()
        .map(|effects| {
            let card = controls_for(Some(effects));
            (
                card.pattern,
                card.low_nm,
                card.high_nm,
                card.purity,
                card.coverage,
                card.seed,
            )
        })
}

/// Diamond, white Opal, Labradorite, Sapphire through the desktop
/// combo. Each look arrives with its own default values, the left material's untouched look
/// goes, one Undo restores the step before. Fails when the desktop keeps the previous look or
/// commits the effects apart from the material.
#[test]
fn combo_picks_carry_each_materials_own_look_in_one_step() {
    let mut state = EditorState::fresh();
    pick(&mut state, "Diamond");
    let plain = state.design.render_effects;
    assert_eq!(structure_of(&state), None);

    pick(&mut state, "Precious Opal (White)");
    let opal = (1, 440.0, 680.0, 0.05, 0.8, "12345".to_owned());
    assert_eq!(structure_of(&state), Some(opal.clone()));
    assert!(state.design.render_effects.inclusion_sigma_s > 0.0);

    pick(&mut state, "Labradorite");
    let labradorite = (2, 400.0, 560.0, 0.06, 0.9, "12345".to_owned());
    assert_eq!(structure_of(&state), Some(labradorite));

    assert!(state.undo().expect("undoes").is_some(), "one step");
    assert_eq!(
        state.design.material.name.as_deref(),
        Some("Precious Opal (White)")
    );
    assert_eq!(structure_of(&state), Some(opal));
    pick(&mut state, "Labradorite");

    pick(&mut state, "Sapphire");
    assert_eq!(
        state.design.render_effects, plain,
        "no inherited schiller or haze"
    );
}

/// Picking the same material again keeps what the cutter changed, and a reseed
/// changes the seed only.
#[test]
fn the_same_pick_keeps_changed_settings_and_a_reseed_changes_the_seed_only() {
    let mut state = EditorState::fresh();
    pick(&mut state, "Labradorite");
    let mut changed = state.design.render_effects;
    if let Some(structure) = changed.structure.as_mut() {
        structure.coverage = 0.5;
    }
    state
        .apply(Edit::SetRenderEffects { effects: changed })
        .expect("the change applies");
    pick(&mut state, "Labradorite");
    assert_eq!(state.design.render_effects, changed);

    let before = controls_for(state.design.render_effects.structure.as_ref());
    let mut after = before.clone();
    reseed(&mut after);
    assert_ne!(after.seed, before.seed);
    after.seed.clone_from(&before.seed);
    assert_eq!(after, before);
}

/// "Set Material" on a guess switches the material's look on in one undo step, as
/// the browser does; a material without a look stays the plain edit.
#[test]
fn a_confirmed_guess_switches_the_look_on() {
    let mut state = EditorState::fresh();
    let original = state.design.render_effects;
    let edit = guessed_material_edit(&state.design, "Precious Opal (White)");
    assert!(matches!(edit, Edit::Batch(ref steps) if steps.len() == 2));
    state.apply(edit).expect("applies");
    assert!(state.design.render_effects.structure.is_some());
    assert!(state.undo().expect("undoes").is_some());
    assert_eq!(state.design.render_effects, original);

    assert!(matches!(
        guessed_material_edit(&state.design, "Sapphire"),
        Edit::SetMaterial { .. }
    ));
}

/// A material edit of the editor's design ends a preview only where
/// the viewport holds that design's planes. Fails when a library row's or a queued job's
/// preview is ended, or when a view that follows the design is told so again. The handlers that
/// ask are driven by the UI harness (`material_edits_end_the_preview`).
#[test]
fn preserve_unrelated_preview() {
    let editor = PlanesOwner::Editor { generation: 2 };
    for (linked, owner, ends) in [
        (false, editor, true),
        // A design that has not claimed the viewport yet.
        (false, PlanesOwner::Builtin, true),
        (false, PlanesOwner::Catalogue { entry_id: 2 }, false),
        (false, PlanesOwner::Job { job_id: 2 }, false),
        (true, editor, false),
        (true, PlanesOwner::Catalogue { entry_id: 2 }, false),
    ] {
        assert_eq!(preview_ends(linked, owner), ends, "{linked} {owner:?}");
    }
}

/// "Use this material" with the material the design has ends a preview through the material
/// resync and touches no solve state.
#[test]
fn using_the_designs_own_material_keeps_the_solve() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.material = named_material(
            &design.material,
            design.meta.refractive_index,
            "Sapphire",
        );
        design.girdle_diameter_mm = Some(6.5);
        let w = TestWindow::on(design);
        w.ui.global::<EditorModel>().set_solve_state(SolverState::Solved);
        let resyncs = Calls::<()>::default();
        let sink = resyncs.sink();
        w.ui.global::<EditorModel>()
            .on_resync_render_material(move || sink(()));
        let generation = w.state.borrow().current_generation();

        // The name, the width, whether the view is linked before; the resyncs and whether it
        // is linked after.
        for (name, width_mm, linked, resynced, linked_after) in [
            (Some("Sapphire"), None, false, 1, true),
            (Some("Sapphire"), None, true, 0, true),
            (None, Some(6.5), false, 0, false),
        ] {
            let row = format!("{name:?} {width_mm:?} {linked}");
            let viewport = w.ui.global::<ViewportModel>();
            viewport.set_viewport_material_linked(linked);
            w.ui.set_toast_visible(false);
            let choice = ExplicitChoice {
                name,
                width_mm,
                preform: None,
                orientation: None,
                axis_plan: None,
                variant: None,
                install: None,
            };
            let answer = apply_explicit_edits(
                &w.ui,
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
                &choice,
            );
            assert_eq!(answer, ExplicitApply::Design, "{row}");
            assert_eq!(resyncs.take().len(), resynced, "{row}");
            assert_eq!(viewport.get_viewport_material_linked(), linked_after, "{row}");
            assert_eq!(w.ui.get_toast_visible(), resynced == 1, "{row}");
            if resynced == 1 {
                assert_eq!(
                    w.message(),
                    (VIEW_FOLLOWS_DESIGN.to_owned(), "info".to_owned())
                );
            }
            assert_eq!(w.state.borrow().current_generation(), generation, "{row}");
            assert_eq!(
                w.ui.global::<EditorModel>().get_solve_state(),
                SolverState::Solved,
                "{row}"
            );
        }
    });
}

#[test]
fn a_plain_whole_number_reads_as_before() {
    assert_eq!(symmetry_order_from_text("8"), Some(8));
    assert_eq!(symmetry_order_from_text("  4 "), Some(4));
    assert_eq!(symmetry_order_from_text("1"), Some(1));
}

#[test]
fn arithmetic_that_works_out_to_a_whole_number_is_accepted() {
    assert_eq!(symmetry_order_from_text("4*2"), Some(8));
    assert_eq!(symmetry_order_from_text("(3 + 1) * 2"), Some(8));
    assert_eq!(symmetry_order_from_text("24 / 4"), Some(6));
}

#[test]
fn zero_fractions_negatives_and_text_are_refused() {
    for text in ["0", "-4", "4.5", "9 / 2", "0 * 5", "abc", "", "4 +", "1e12"] {
        assert_eq!(symmetry_order_from_text(text), None, "{text:?}");
    }
}

#[test]
fn an_unreadable_symmetry_order_is_refused_with_its_reason() {
    let design = round_brilliant();
    let mirror = design.meta.mirror;
    for text in ["abc", "0", "-3", "2.5", ""] {
        assert_eq!(
            symmetry_preview(&design, text, mirror),
            SymmetryPreview::Refused(
                "Symmetry order must be a positive whole number.".to_owned()
            ),
            "{text:?}"
        );
    }
    for text in ["4*2", "8"] {
        assert_eq!(
            symmetry_preview(&design, text, mirror),
            SymmetryPreview::Unchanged,
            "{text:?}"
        );
    }

    let incomplete = tiers_incomplete_under_proposed_symmetry(&design, 7, mirror);
    assert!(incomplete > 0, "test premise");
    assert_eq!(
        symmetry_preview(&design, "7", mirror),
        SymmetryPreview::Effect(incomplete_text(incomplete))
    );

    let refusal = edit_refusal(
        &design,
        Edit::SetSchedule {
            gear_teeth: design.meta.gear_teeth,
            symmetry_order: 4_000_000_000,
            mirror,
        },
    )
    .expect("the design refuses the order");
    assert_eq!(
        symmetry_preview(&design, "4000000000", mirror),
        SymmetryPreview::Refused(refusal)
    );

    for (count, sentence) in [
        (0, "No tiers would become incomplete orbits."),
        (1, "1 tier would become incomplete orbits."),
        (3, "3 tiers would become incomplete orbits."),
    ] {
        assert_eq!(incomplete_text(count), sentence);
    }
}

#[test]
fn an_unchanged_symmetry_is_no_proposal() {
    let design = EditorState::fresh().design.clone();
    let effect = || SymmetryPreview::Effect("No tiers would become incomplete orbits.".to_owned());
    for text in ["8", "4*2", " 8 "] {
        assert_eq!(
            symmetry_preview(&design, text, true),
            SymmetryPreview::Unchanged,
            "{text:?}"
        );
    }
    assert_eq!(symmetry_preview(&design, "8", false), effect());
    assert_eq!(symmetry_preview(&design, "4", true), effect());
    assert_eq!(
        symmetry_preview(&design, "abc", true),
        SymmetryPreview::Refused(UNREADABLE_ORDER_TEXT.to_owned())
    );
    let refusal = edit_refusal(
        &design,
        Edit::SetSchedule {
            gear_teeth: design.meta.gear_teeth,
            symmetry_order: 721,
            mirror: true,
        },
    )
    .expect("the design refuses the order");
    assert_eq!(
        symmetry_preview(&design, "721", true),
        SymmetryPreview::Refused(refusal)
    );
}

#[test]
fn the_preview_callback_says_whether_there_is_a_change() {
    on_ui_thread(|| {
        let w = TestWindow::on(EditorState::fresh().design.clone());
        setup_apply_symmetry_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let editor = w.ui.global::<EditorModel>();
        for (text, mirror, answer, shown, refused) in [
            ("abc", true, true, UNREADABLE_ORDER_TEXT, true),
            (
                "8",
                false,
                true,
                "No tiers would become incomplete orbits.",
                false,
            ),
            ("8", true, false, "", false),
        ] {
            let got = editor.invoke_request_symmetry_preview(text.into(), mirror);
            assert_eq!(got, answer, "{text} {mirror}");
            assert_eq!(editor.get_symmetry_preview_text().as_str(), shown);
            assert_eq!(editor.get_symmetry_preview_refused(), refused);
        }

        let generation = w.state.borrow().current_generation();
        assert!(editor.invoke_apply_symmetry("4*2".into(), true));
        assert_eq!(w.state.borrow().current_generation(), generation);
        assert!(w.state.borrow_mut().undo().expect("nothing to undo").is_none());
    });
}

#[test]
fn the_callbacks_answer_the_reason_and_whether_it_was_applied() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        setup_apply_symmetry_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let editor = w.ui.global::<EditorModel>();
        let order = || w.state.borrow().design.meta.symmetry_order;
        let (own_order, own_mirror) = (order(), w.state.borrow().design.meta.mirror);

        editor.invoke_request_symmetry_preview("abc".into(), true);
        assert_eq!(
            editor.get_symmetry_preview_text().as_str(),
            UNREADABLE_ORDER_TEXT
        );
        assert!(editor.get_symmetry_preview_refused());
        editor.invoke_request_symmetry_preview("8".into(), false);
        assert_eq!(
            editor.get_symmetry_preview_text().as_str(),
            "No tiers would become incomplete orbits."
        );
        assert!(!editor.get_symmetry_preview_refused());

        assert!(!editor.invoke_apply_symmetry("abc".into(), true));
        assert_eq!(
            w.message(),
            (UNREADABLE_ORDER_TEXT.to_owned(), "error".to_owned())
        );
        assert!(editor.invoke_apply_symmetry(own_order.to_string().into(), own_mirror));
        assert_eq!(w.state.borrow().current_generation(), 0);

        assert!(editor.invoke_apply_symmetry("4".into(), true));
        assert_eq!(order(), 4);
        let generation = w.state.borrow().current_generation();
        assert!(generation > 0);
        assert_eq!(w.planned_generation(), generation);

        let refusal = edit_refusal(
            &w.state.borrow().design,
            Edit::SetSchedule {
                gear_teeth: w.state.borrow().design.meta.gear_teeth,
                symmetry_order: 4_000_000_000,
                mirror: true,
            },
        )
        .expect("the design refuses the order");
        assert!(!editor.invoke_apply_symmetry("4000000000".into(), true));
        assert_eq!(w.message(), (refusal, "error".to_owned()));

        w.answer_settle(2);
        assert!(!editor.invoke_apply_symmetry("2".into(), true));
        assert_eq!(order(), 4);
        assert_eq!(w.state.borrow().current_generation(), generation);

        w.answer_settle(0);
        editor.invoke_request_symmetry_preview("abc".into(), true);
        assert!(editor.invoke_apply_symmetry("6".into(), true));
        assert_eq!(editor.get_symmetry_preview_text().as_str(), "");
        assert!(!editor.get_symmetry_preview_refused());

        // Two steps in all: the orders 4 and 6. Nothing else made one.
        assert!(w.state.borrow_mut().undo().expect("undoes 6").is_some());
        assert_eq!(order(), 4);
        assert!(w.state.borrow_mut().undo().expect("undoes 4").is_some());
        assert_eq!(order(), own_order);
        assert!(w.state.borrow_mut().undo().expect("nothing to undo").is_none());
    });
}

/// The combo rows of the built-in materials, pushed into the window.
fn push_options(w: &TestWindow) -> Vec<String> {
    let options = w.state.borrow().material_combo_options(&[]);
    let rows: Vec<SharedString> = options
        .iter()
        .map(|option| SharedString::from(option.as_str()))
        .collect();
    w.ui.global::<EditorModel>()
        .set_material_combo_options(ModelRc::new(VecModel::from(rows)));
    options
}

fn row_of(options: &[String], name: &str) -> i32 {
    options
        .iter()
        .position(|option| option == name)
        .and_then(|index| i32::try_from(index).ok())
        .expect("the combo lists the material")
}

/// The handlers of the Design sheet and the banner, on `w`.
fn setup_design_sheet(w: &TestWindow) {
    for setup in [
        setup_material_row_callbacks,
        setup_material_guess_set_callback,
        setup_apply_symmetry_callback,
        setup_material_suggestion_accept_callback,
    ] {
        setup(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
    }
}

#[test]
fn every_material_and_symmetry_action_settles_first() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.material.name = Some("Labradorite".to_owned());
        let w = TestWindow::on(design);
        let viewport = w.ui.global::<ViewportModel>();
        viewport.set_shows_editor_design(true);
        let options = push_options(&w);
        setup_design_sheet(&w);
        let notes = Rc::new(RefCell::new(Vec::new()));
        let (state, seen) = (Rc::clone(&w.state), Rc::clone(&notes));
        w.ui.global::<TypedDrafts>().on_settle(move || {
            seen.borrow_mut().push(state.try_borrow_mut().is_ok());
            2
        });
        let before = w.state.borrow().design.clone();

        let editor = w.ui.global::<EditorModel>();
        editor.invoke_material_picked(row_of(&options, "Sapphire"));
        editor.invoke_set_material_from_guess("Sapphire".into());
        editor.invoke_apply_symmetry("4".into(), true);
        editor.invoke_material_suggestion_accept("Sapphire".into());
        let answer = editor.invoke_apply_named_material("Sapphire".into(), 0.0);

        assert_eq!(answer, ExplicitApply::Busy.code());
        assert_eq!(*notes.borrow(), [true; 5], "asked with no borrow held");
        assert_eq!(w.state.borrow().design, before);
        assert_eq!(w.state.borrow().current_generation(), 0);
        assert!(w.state.borrow_mut().undo().expect("nothing to undo").is_none());

        // A library design on the picture: the caller's route, nothing is asked.
        viewport.set_shows_editor_design(false);
        assert_eq!(
            editor.invoke_apply_named_material("Sapphire".into(), 0.0),
            ExplicitApply::Library.code()
        );
        assert_eq!(notes.borrow().len(), 5);
    });
}

#[test]
fn setting_the_guessed_material_the_design_has_records_nothing() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.material.name = Some("Sapphire".to_owned());
        let w = TestWindow::on(design);
        setup_design_sheet(&w);

        w.ui.global::<EditorModel>()
            .invoke_set_material_from_guess("Sapphire".into());

        assert_eq!(w.state.borrow().current_generation(), 0);
        assert!(w.state.borrow_mut().undo().expect("nothing to undo").is_none());
    });
}

#[test]
fn a_waiting_change_lands_before_the_new_material() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        let mut labradorite = design.material.clone();
        labradorite.name = Some("Labradorite".to_owned());
        let edit = material_pick_edit(&design, labradorite);
        design.apply_edit(edit).expect("the pick applies");
        assert!(design.render_effects.structure.is_some(), "test premise");
        let w = TestWindow::on(design);
        let options = push_options(&w);
        setup_design_sheet(&w);
        let start = w.state.borrow().design.clone();
        let state = Rc::clone(&w.state);
        let waiting = Cell::new(true);
        w.ui.global::<TypedDrafts>().on_settle(move || {
            if waiting.replace(false) {
                let mut st = state.borrow_mut();
                let mut effects = st.design.render_effects;
                effects.girdle_frosted = true;
                st.apply(Edit::SetRenderEffects { effects })
                    .expect("the waiting change applies");
            }
            0
        });

        w.ui.global::<EditorModel>()
            .invoke_material_picked(row_of(&options, "Sapphire"));

        {
            let st = w.state.borrow();
            assert_eq!(st.design.material.name.as_deref(), Some("Sapphire"));
            assert!(st.design.render_effects.structure.is_none());
            assert!(st.design.render_effects.girdle_frosted);
        }
        assert!(w.state.borrow_mut().undo().expect("undoes the pick").is_some());
        {
            let st = w.state.borrow();
            assert_eq!(st.design.material.name.as_deref(), Some("Labradorite"));
            assert!(st.design.render_effects.structure.is_some());
            assert!(st.design.render_effects.girdle_frosted);
        }
        assert!(w.state.borrow_mut().undo().expect("undoes the change").is_some());
        assert_eq!(w.state.borrow().design, start);
    });
}

#[test]
fn a_pick_of_the_present_row_makes_no_step_and_a_refused_index_answers_why() {
    on_ui_thread(|| {
        let mut design = round_brilliant();
        design.material.name = Some("Diamond".to_owned());
        let w = TestWindow::on(design);
        let options = push_options(&w);
        setup_design_sheet(&w);
        let editor = w.ui.global::<EditorModel>();
        let sapphire = row_of(&options, "Sapphire");
        editor.invoke_material_picked(sapphire);
        let generation = w.state.borrow().current_generation();
        assert!(generation > 0, "the first pick is a step");

        editor.invoke_material_picked(sapphire);
        assert_eq!(w.state.borrow().current_generation(), generation);

        assert_eq!(
            editor.invoke_commit_ri_override("0.5".into()).as_str(),
            "Refractive index override must be a finite number greater than 1.0."
        );
        assert_eq!(w.state.borrow().current_generation(), generation);
    });
}

#[test]
fn an_explicit_apply_of_a_landing_settles_the_queue_only() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        let calls = Rc::new(Cell::new(0_u32));
        let seen = Rc::clone(&calls);
        w.ui.global::<TypedDrafts>().on_settle(move || {
            seen.set(seen.get() + 1);
            0
        });
        let choice = ExplicitChoice {
            name: Some("Sapphire"),
            width_mm: None,
            preform: None,
            orientation: None,
            axis_plan: None,
            variant: None,
            install: None,
        };
        let apply = || {
            apply_explicit_edits(
                &w.ui,
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
                &choice,
            )
        };
        assert_eq!(apply(), ExplicitApply::Design);
        assert_eq!(calls.get(), 0);

        let held = w.state.borrow_mut();
        assert_eq!(apply(), ExplicitApply::Busy);
        assert_eq!(w.message().0, BUSY_EDIT_TEXT);
        drop(held);
    });
}
