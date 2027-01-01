use super::{solve::land_solved, *};
use crate::{
    gui::{
        background::Lost,
        optics::{
            dialog_color::DialogColor,
            draft_session::DraftSession,
            physics_solver::SolveOutcome,
            physics_state::Prefill,
        },
    },
    harness_support::refuse_next_thread,
};
use pleochroma::optics::chromophore::{ColorRecipe, ResolvedBands, resolve};
use pleochroma_cut_core::material::ColorMode;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::KeptFrom;

mod keep;
mod window_rows;

/// The sentence of a calculation that a solver panic ended.
const LOST_TO_A_PANIC: &str =
    "The color could not be calculated: the work stopped because of an internal error.";

#[test]
fn the_window_gets_the_two_proposals_through_two_serials() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<PhysicscolorModel>();
        let view = PhysicsView::default();
        push_view(&ui, &view, None);
        assert_eq!((model.get_prefill_serial(), model.get_mix_serial()), (0, 0));

        let whole = Prefill {
            ri: 1.5,
            dispersion: 0.25,
            birefringence: 0.5,
            specific_gravity: 3.5,
            crystal_system_idx: 1,
            optical_character_idx: 2,
            biaxial_delta: 0.125,
        };
        push_view(&ui, &view, Some(&OpticsProposal::Host(whole)));
        assert_eq!((model.get_prefill_serial(), model.get_mix_serial()), (1, 0));
        assert_eq!(model.get_prefill_ri(), 1.5);
        assert_eq!(model.get_prefill_dispersion(), 0.25);
        assert_eq!(model.get_prefill_birefringence(), 0.5);
        assert_eq!(model.get_prefill_sg(), 3.5);
        assert_eq!(model.get_prefill_crystal_system_idx(), 1);
        assert_eq!(model.get_prefill_optical_character_idx(), 2);
        assert_eq!(model.get_prefill_biaxial_delta(), 0.125);

        let mix = OpticsProposal::Mix {
            ri: 1.75,
            specific_gravity: 4.25,
        };
        push_view(&ui, &view, Some(&mix));
        assert_eq!((model.get_prefill_serial(), model.get_mix_serial()), (1, 1));
        assert_eq!(model.get_prefill_ri(), 1.75);
        assert_eq!(model.get_prefill_sg(), 4.25);
        assert_eq!(model.get_prefill_dispersion(), 0.25);
    });
}

#[test]
fn a_refused_start_ends_the_search_in_the_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let fault = refuse_next_thread("physics-color-solver");
        let model = ui.global::<PhysicscolorModel>();
        model.invoke_set_mode(true, 0);

        assert!(fault.reached());
        assert!(!state.lock().unwrap().solving);
        assert!(!model.get_solving());
        assert_eq!(model.get_solve_progress(), "");
        assert_eq!(
            model.get_note_text(),
            "The color could not be calculated: the worker thread could not be created \
             (refused by the UI harness)."
        );
    });
}

#[test]
fn only_the_current_answer_lands_in_the_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let cat = ChromophoreCatalogue::global();
        let old = state.lock().unwrap().pick([200, 30, 60], cat);
        let new = state.lock().unwrap().pick([20, 20, 200], cat);
        let lost = |generation| SolveOutcome {
            generation,
            result: Err(SolveFailure::Lost(Lost::Panicked)),
        };
        let model = ui.global::<PhysicscolorModel>();

        land_solved(&ui, &state, lost(old.generation));
        assert_eq!(model.get_note_text(), "");
        assert!(state.lock().unwrap().solving);

        land_solved(&ui, &state, lost(new.generation));
        assert_eq!(model.get_note_text(), LOST_TO_A_PANIC);
        assert!(!state.lock().unwrap().solving);
    });
}

#[test]
fn the_keep_swatch_restores_the_color_and_its_index() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let drafts = DraftSession::default();
        let state = setup_physics_callbacks(&ui, &ctx, &drafts);
        let model = ui.global::<PhysicscolorModel>();
        let swatch = |idx: i32| model.invoke_color_preset_chosen(idx);

        let opened = DialogColor {
            bands: Some(vec![[500.0, 40.0, 0.25]]),
            triple: Some([0.4, 0.5, 0.6]),
            rays: None,
        };
        drafts.open_with_color(opened.clone(), Some(KeptFrom::Saved));
        assert_eq!(swatch(1), 1);
        assert_eq!(swatch(CUSTOM_KEEP_COLOR_INDEX), CUSTOM_KEEP_COLOR_INDEX);
        assert_eq!(drafts.color(), opened);
        assert_eq!(state.lock().unwrap().mode.fantasy_rgb, [0.4, 0.5, 0.6]);

        let on_a_swatch = DialogColor {
            triple: Some(absorption_rgb_for_color_index(1)),
            ..DialogColor::default()
        };
        drafts.open_with_color(on_a_swatch.clone(), None);
        assert_eq!(swatch(CUSTOM_KEEP_COLOR_INDEX), 1);
        assert_eq!(drafts.color(), on_a_swatch);

        let cat = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("corundum", cat.data_version);
        recipe.set_amount("Cr", 0.3);
        let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
        recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        let json = ColorMode::physics(recipe, [0.0; 3])
            .try_to_json()
            .expect("the mode serializes");
        *state.lock().unwrap() = PhysicsState::open(&json, [0.0; 3], "Ruby", 0.0, cat, 0);
        let rgb = state.lock().unwrap().recipe_rgb().expect("a recipe");
        drafts.open_with_color(DialogColor::default(), None);
        drafts.offer_recipe(rgb);
        assert_eq!(swatch(1), 1);
        assert_eq!(swatch(CUSTOM_KEEP_COLOR_INDEX), CUSTOM_KEEP_COLOR_INDEX);
        let held = state.lock().unwrap();
        if !PHYSICS_COLOR_UI {
            assert!(!held.is_physics());
        }
        assert_eq!(held.mode.fantasy_rgb, rgb);
    });
}

#[test]
fn strength_slider_edits_publish_exact_recipe_ticks() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let model = ui.global::<PhysicscolorModel>();
        let cat = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("corundum", cat.data_version);
        recipe.set_amount("Cr", 0.3);
        recipe.set_strength(1.023);
        let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
        recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        let json = ColorMode::physics(recipe, [0.0; 3])
            .try_to_json()
            .expect("the mode serializes");
        *lock(&state) = PhysicsState::open(&json, [0.0; 3], "Ruby", 0.0, cat, 0);
        let read_strength = || lock(&state).recipe().expect("the recipe is loaded").strength;
        push_view(&ui, &lock(&state).view(cat), None);
        assert_eq!(read_strength(), 1.023);
        assert_eq!(model.get_strength(), 1.023);
        model.invoke_strength_changed(f32::NAN);
        assert_eq!(read_strength(), 1.023);

        for (offered, recipe, shown) in [
            (1.05_f32.next_down(), 1.05, 1.05),
            (1.0_f32.next_down(), 1.0, 1.0),
            (1.25_f32.next_down(), 1.25, 1.25),
            (0.0, 0.05, 0.05),
            (11.0, 10.0, 10.0),
        ] {
            model.invoke_strength_changed(offered);
            assert_eq!(read_strength(), recipe);
            assert_eq!(model.get_strength(), shown);
        }
        model.invoke_strength_released();
        model.invoke_undo();
        assert_eq!(read_strength(), 1.023, "undo recovers the unedited value");
        assert_eq!(model.get_strength(), 1.023);
    });
}

#[test]
fn the_host_list_comes_from_the_catalogue() {
    let cat = ChromophoreCatalogue::global();
    let names: Vec<SharedString> = cat
        .hosts
        .iter()
        .map(|h| SharedString::from(h.name.as_str()))
        .collect();
    assert_eq!(host_names(cat), names);
    assert_eq!(names[0], "Andalusite");

    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let _state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let model = ui.global::<PhysicscolorModel>();
        let before = model.get_host_names();
        model.invoke_view_changed(false);
        let after = model.get_host_names();
        assert!(before == after, "the model is not replaced by an edit");
        assert_eq!(after.iter().collect::<Vec<_>>(), names);
    });
}

#[test]
fn the_closed_dialog_ends_its_search() {
    use std::sync::atomic::Ordering;

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = setup_physics_callbacks(&ui, &ctx, &DraftSession::default());
        let job = state
            .lock()
            .unwrap()
            .pick([200, 30, 60], ChromophoreCatalogue::global());
        let model = ui.global::<PhysicscolorModel>();
        model.set_solving(true);
        model.set_can_stop(true);
        model.set_solve_progress("Solving...".into());

        model.invoke_dialog_closed();
        assert!(job.cancel.load(Ordering::SeqCst));
        assert!(!state.lock().unwrap().solving);
        assert!(!model.get_solving());
        assert!(!model.get_can_stop());
        assert_eq!(model.get_solve_progress(), "");

        let note = model.get_note_text();
        land_solved(
            &ui,
            &state,
            SolveOutcome {
                generation: job.generation,
                result: Err(SolveFailure::Lost(Lost::Panicked)),
            },
        );
        assert_eq!(model.get_note_text(), note);
        model.invoke_dialog_closed();
        assert!(!state.lock().unwrap().solving);
        assert_eq!(model.get_solve_progress(), "");

        let ctrl = Ctrl {
            state: Arc::clone(&state),
            worker: Arc::new(SolverWorker::new(|_| {})),
            ui: ui.as_weak(),
            render_ctx: Arc::clone(&ctx),
            drafts: DraftSession::default(),
            progress: ProgressTicker::default(),
        };
        start_progress_ticker(&ctrl);
        assert!(ctrl.progress.0.running());
        dialog_closed(&ctrl);
        assert!(!ctrl.progress.0.running());
    });
}

/// An ended search is told to stop and its late answer is dropped, also after a newer search of
/// the same window has started; another window's search goes on.
#[test]
fn an_ended_search_delivers_nothing_and_leaves_the_other_window_alone() {
    use pleochroma::optics::chromophore::PhysicsSolveError;
    use std::sync::atomic::Ordering;

    let cat = ChromophoreCatalogue::global();
    let open = || {
        let mut state = PhysicsState::open("", [0.0; 3], "Ruby", 0.0, cat, 0);
        state.set_mode(true, None, cat);
        state
    };
    let (mut a, mut b) = (open(), open());
    let first = a.pick([200, 30, 40], cat);
    let second = b.pick([200, 30, 40], cat);
    let late = || {
        Err(SolveFailure::Solver(
            PhysicsSolveError::RecipeDidNotResolve,
        ))
    };

    a.cancel_solves();
    let note = a.view(cat).note_text;
    assert!(!a.finish_solve(first.generation, late(), cat));
    assert!(first.cancel.load(Ordering::SeqCst));
    assert!(!a.solving);
    assert_eq!(a.progress_text(), "");
    assert_eq!(a.view(cat).note_text, note);
    assert!(!second.cancel.load(Ordering::SeqCst));
    assert!(b.solving);

    // Nothing runs any more.
    a.cancel_solves();
    assert!(!a.solving);

    let third = a.pick([30, 200, 40], cat);
    assert!(!a.finish_solve(first.generation, late(), cat));
    assert!(a.solving);
    assert!(!third.cancel.load(Ordering::SeqCst));
    assert!(a.finish_solve(third.generation, late(), cat));

    assert!(b.finish_solve(second.generation, late(), cat));
}

fn physics_ruby_without_bands() -> pleochroma::optics::materials::GemMaterial {
    // A pure-host recipe resolves to NO bands: the flag must not be inferred from them.
    pleochroma::optics::materials::GemMaterial::new_custom(
        "Pure Host",
        1.76,
        0.018,
        -0.008,
        [0.0; 3],
    )
}

fn pure_host_context() -> RenderContext {
    RenderContext {
        custom_materials: Arc::new(vec![physics_ruby_without_bands()]),
        material_name: "Pure Host".to_string(),
        ..RenderContext::default()
    }
}

#[test]
fn the_render_context_derives_the_flag_from_the_explicit_list() {
    let mut ctx = pure_host_context();
    assert!(!ctx.physics_color(), "not flagged yet");
    ctx.set_custom_material_physics("pure host", true);
    assert!(ctx.physics_color(), "case-insensitive, and no bands needed");
    // The editor's override (what the design traces) wins over the selected name.
    ctx.material_override = Some(pleochroma::optics::materials::GemMaterial::diamond());
    assert!(!ctx.physics_color());
    ctx.material_override = None;
    ctx.set_custom_material_physics("Pure Host", false);
    assert!(!ctx.physics_color());
}

/// The absorption scale follows the material's own `AbsorptionUnit` tag, not the physics-color
/// flag: a `ModelUnit` material (flagged or not) gets `1 / K`, a `PerMm` one (what a physics
/// recipe builds) takes the 7 mm default over the design's model width. The two values nearly
/// coincide (7 / 17.6 ~ 1 / 2.52), so the test asserts each exact formula instead.
#[test]
fn export_and_remote_snapshots_apply_the_default_width_to_a_physics_material() {
    use crate::bridge::export_thread::SceneSnapshot;
    use pleochroma::{
        optics::materials::AbsorptionUnit,
        render_setup::{MODEL_UNIT_FACE_UP_PATH, absorption_path_scale_for, measure_model_width},
    };
    let capture = |physics: bool, unit: AbsorptionUnit| {
        let mut ctx = pure_host_context();
        ctx.custom_materials = Arc::new(vec![
            physics_ruby_without_bands().with_absorption_unit(unit),
        ]);
        ctx.set_custom_material_physics("Pure Host", physics);
        let model_width = measure_model_width(&ctx.active_planes);
        let snapshot = SceneSnapshot::capture(&Mutex::new(ctx)).expect("resolves");
        (snapshot, model_width)
    };
    let calibrated = 1.0 / MODEL_UNIT_FACE_UP_PATH;
    for physics in [false, true] {
        let (model_unit, _) = capture(physics, AbsorptionUnit::ModelUnit);
        assert_eq!(model_unit.material.absorption_path_scale, calibrated);
    }
    let (per_mm, model_width) = capture(true, AbsorptionUnit::PerMm);
    let expected = absorption_path_scale_for(AbsorptionUnit::PerMm, 0.0, model_width)
        .expect("the default design measures");
    assert_eq!(per_mm.material.absorption_path_scale, expected);
}

/// Without the physics editor an opened file's "edited by an older version" question is
/// answered "keep the recipe" on the spot: the recipe's material replaces the edited one and
/// renders as physics again.
#[test]
fn keeping_the_pending_recipe_restores_the_recipe_material() {
    use pleochroma::optics::{fluorescence::Fluorescence, materials::GemMaterial};
    let edited = GemMaterial::new_custom("Pure Host", 1.76, 0.018, -0.008, [0.9, 0.1, 0.1]);
    let from_recipe = GemMaterial::new_custom("Pure Host", 1.76, 0.018, -0.008, [0.0; 3]);
    assert_ne!(edited.absorption, from_recipe.absorption);
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![edited]),
        material_name: "Pure Host".to_string(),
        dirty: false,
        pending_color_choice: Some((
            "Pure Host".to_string(),
            from_recipe.clone(),
            Fluorescence::new(Vec::new()),
        )),
        ..RenderContext::default()
    };
    assert!(
        !ctx.physics_color(),
        "the edited color is in use until answered"
    );

    assert_eq!(keep_pending_recipe(&mut ctx).as_deref(), Some("Pure Host"));
    assert!(ctx.pending_color_choice.is_none());
    assert_eq!(ctx.custom_materials[0].absorption, from_recipe.absorption);
    assert!(ctx.physics_color());
    assert!(ctx.dirty, "the viewport re-renders with the recipe");

    assert_eq!(keep_pending_recipe(&mut ctx), None, "nothing left to apply");
}

/// The recipe's material was built at the width of the opening, so keeping it sizes its zones
/// for the width the stone has now.
#[test]
fn keeping_the_recipe_gives_the_zones_the_present_width() {
    use crate::gui::rough_colour::test_store::watermelon;
    use pleochroma::optics::{
        fluorescence::Fluorescence, materials::GemMaterial, zoning::ZoneShape,
    };
    use pleochroma_cut_core::rough_plan::zoned_plan::make_relative;
    use pleochroma_editor::color_pattern::records::install_decoded_zoning;

    let unit = make_relative(&watermelon(), 6.0).expect("a unit rod");
    let named = |name: &str| {
        let mut material = GemMaterial::diamond();
        material.name = name.to_owned();
        material
    };
    let mut melon = named("Melon");
    install_decoded_zoning(&mut melon, &unit, true, 7.0).expect("fits 7 mm");
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![melon.clone(), named("Plain")]),
        stone_width_mm: 14.0,
        ..RenderContext::default()
    };
    ctx.relative_zones.set("Melon", Some(unit));
    size_relative_materials(&mut ctx);

    let mut recipe = melon;
    recipe.birefringence_delta = 0.02;
    ctx.pending_color_choice = Some((
        "Melon".to_owned(),
        recipe,
        Fluorescence::new(Vec::new()),
    ));
    assert_eq!(keep_pending_recipe(&mut ctx).as_deref(), Some("Melon"));
    let kept = &ctx.custom_materials[0];
    assert_eq!(kept.birefringence_delta, 0.02);
    let zoning = kept.zoning.as_ref().expect("zones");
    let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
        panic!("the rod is a cylinder");
    };
    assert!((r_out - 7.0).abs() < 1e-6, "{r_out}");
    assert!(!ctx.relative_zones.needs(14.0));

    let mut plain = named("Plain");
    plain.birefringence_delta = 0.02;
    ctx.pending_color_choice = Some((
        "Plain".to_owned(),
        plain.clone(),
        Fluorescence::new(Vec::new()),
    ));
    assert_eq!(keep_pending_recipe(&mut ctx).as_deref(), Some("Plain"));
    assert_eq!(ctx.custom_materials[1], plain);
    assert_eq!(ctx.relative_zones.get("Plain"), None);

    let held = ctx.custom_materials.to_vec();
    assert_eq!(keep_pending_recipe(&mut ctx), None);
    assert_eq!(ctx.custom_materials.to_vec(), held);
}

/// The color-conflict question is answered by exactly two explicit values (`ConflictAnswer`);
/// each takes effect once and the answer "Use Edited Color" drops the recipe without applying
/// it. No dismissal value can take `pending_color_choice`.
#[test]
fn the_color_conflict_is_answered_by_two_explicit_values_once() {
    use pleochroma::optics::{fluorescence::Fluorescence, materials::GemMaterial};
    let recipe = GemMaterial::new_custom("Pure Host", 1.76, 0.018, -0.008, [0.0; 3]);
    let edited = GemMaterial::new_custom("Pure Host", 1.76, 0.018, -0.008, [0.9, 0.1, 0.1]);
    let pending = || {
        Some((
            "Pure Host".to_string(),
            recipe.clone(),
            Fluorescence::new(Vec::new()),
        ))
    };
    let mut ctx = RenderContext {
        custom_materials: Arc::new(vec![edited.clone()]),
        pending_color_choice: pending(),
        ..RenderContext::default()
    };
    // Unanswered: nothing has taken the recipe.
    assert!(ctx.pending_color_choice.is_some());
    let used = answer_pending(&mut ctx, ConflictAnswer::UseEdited);
    assert_eq!(used.as_deref(), Some("Pure Host"));
    assert!(ctx.pending_color_choice.is_none());
    assert_eq!(
        ctx.custom_materials[0].absorption, edited.absorption,
        "Use Edited Color keeps the edited material"
    );
    assert_eq!(answer_pending(&mut ctx, ConflictAnswer::UseEdited), None);

    ctx.pending_color_choice = pending();
    let kept = answer_pending(&mut ctx, ConflictAnswer::KeepRecipe);
    assert_eq!(kept.as_deref(), Some("Pure Host"));
    assert_eq!(ctx.custom_materials[0].absorption, recipe.absorption);
    assert_eq!(answer_pending(&mut ctx, ConflictAnswer::KeepRecipe), None);
}
