use super::*;
use crate::{
    AngleItem, SolverState,
    bridge::{preview_render::material_ri_at_sodium_d, render_thread::PlanesOwner},
    gui::editor::callbacks::test_window::{TestWindow, round_brilliant},
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut_core::{ConstraintTier, Design, History, MaterialSelection};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::EditorSession;
use slint::{ModelRc, VecModel};
mod resync;
mod stone_controls;

/// The Stone tab wired over `design`, its controls showing the design's effects, the strip as
/// after a solve.
fn stone_tab(design: Design) -> TestWindow {
    let w = TestWindow::on(design);
    setup_stone_tab_callbacks(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    // The picture is the editor's design.
    w.ui.global::<ViewportModel>().set_view_owner(1);
    stone_effects::push_effects_to_controls(&w.ui, &w.state.borrow().design.render_effects);
    let model = w.ui.global::<EditorModel>();
    model.set_solve_state(SolverState::Solved);
    model.set_status_text("Closed solid".into());
    model.set_facet_count(57);
    model.set_cutting_rows(ModelRc::new(VecModel::from(vec![AngleItem::default()])));
    w
}

fn stone_flush(w: &TestWindow) -> i32 {
    w.ui.global::<SettingsModel>().invoke_flush_pending_effects()
}

fn effect_waits(w: &TestWindow) -> bool {
    w.ui.global::<EditorModel>().get_live_effect_edit_pending()
}

fn solve_state(w: &TestWindow) -> SolverState {
    w.ui.global::<EditorModel>().get_solve_state()
}

fn set_frosted(w: &TestWindow, frosted: bool) {
    let settings = w.ui.global::<SettingsModel>();
    settings.set_girdle_frosted(frosted);
    settings.invoke_stone_effects_edited();
}

#[test]
fn a_stone_commit_that_changes_nothing_keeps_the_solve() {
    on_ui_thread(|| {
        let w = stone_tab(round_brilliant());
        set_frosted(&w, true);
        set_frosted(&w, false);
        assert!(effect_waits(&w));

        assert_eq!(stone_flush(&w), 0);
        assert!(!effect_waits(&w));
        let model = w.ui.global::<EditorModel>();
        assert_eq!(solve_state(&w), SolverState::Solved);
        assert_eq!(model.get_status_text().as_str(), "Closed solid");
        assert_eq!(model.get_facet_count(), 57);
        assert_eq!(slint::Model::row_count(&model.get_cutting_rows()), 1);
        assert!(!w.state.borrow().history().can_undo());
    });
}

#[test]
fn a_stone_commit_for_a_replaced_design_shows_the_new_designs_effects() {
    on_ui_thread(|| {
        let w = stone_tab(round_brilliant());
        let settings = w.ui.global::<SettingsModel>();
        settings.set_girdle_frosted(false);
        settings.set_edge_rounding_radius(0.02);
        settings.invoke_stone_effects_edited();
        let mut next = round_brilliant();
        next.render_effects.girdle_frosted = true;
        let next = EditorSession::with_history(next, History::new());
        w.state
            .borrow_mut()
            .replace_wholesale(EditorState::fresh_from_session(next));

        assert_eq!(stone_flush(&w), 0);
        assert!(settings.get_girdle_frosted());
        assert!(settings.get_edge_rounding_radius().abs() < f32::EPSILON);
        let st = w.state.borrow();
        assert!(st.design.render_effects.girdle_frosted);
        assert_eq!(st.history().len_undo(), 0);
        assert!(stone_effects::context_matches(
            &RenderContext::lock(&w.render_ctx),
            &st.design.render_effects
        ));
        assert_eq!(solve_state(&w), SolverState::Solved);
    });
}

#[test]
fn a_stone_commit_that_changes_the_design_is_one_undo_step() {
    on_ui_thread(|| {
        let w = stone_tab(round_brilliant());
        set_frosted(&w, true);
        assert_eq!(stone_flush(&w), 0);
        assert_eq!(stone_flush(&w), 0);
        assert!(w.state.borrow().design.render_effects.girdle_frosted);
        assert_eq!(w.state.borrow().history().len_undo(), 1);
        assert!(!effect_waits(&w));
    });
}

#[test]
fn a_stone_commit_waits_while_the_axis_is_dragged_or_the_design_is_in_use() {
    on_ui_thread(|| {
        let w = stone_tab(round_brilliant());
        assert_eq!(stone_flush(&w), 0);
        set_frosted(&w, true);

        let axis = w.ui.global::<CrystalAxisModel>();
        axis.set_dragging(true);
        assert_eq!(stone_flush(&w), 1);
        axis.set_dragging(false);
        assert!(effect_waits(&w));
        assert_eq!(w.state.borrow().history().len_undo(), 0);

        let held = w.state.borrow_mut();
        assert_eq!(stone_flush(&w), 1);
        drop(held);
        assert!(effect_waits(&w));
        assert_eq!(w.state.borrow().history().len_undo(), 0);

        assert_eq!(stone_flush(&w), 0);
        assert_eq!(w.state.borrow().history().len_undo(), 1);
    });
}

/// Two crown tiers, C2 following C1 by 2 degrees, then C1 moved so far that C2 would come out
/// at 91: every edit of this design is refused.
fn design_refusing_every_edit() -> Design {
    let mut session = EditorSession::fresh();
    for (name, angle) in [("C1", 30.0), ("C2", 32.0)] {
        let tier = ConstraintTier {
            angle_deg: angle,
            name: name.to_owned(),
            indices: vec![0.0, 24.0],
            constraint: MeetConstraint::ScaleReference(0.65),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let index = session.design.tiers.len();
        session
            .apply(Edit::AddTier { index, tier })
            .expect("a tier is added");
    }
    session
        .set_tier_relation(1, "C1 + 2")
        .expect("the relation holds")
        .expect("the relation is an edit");
    session.design.tiers[0].angle_deg = 89.0;
    session.design
}

#[test]
fn a_refused_stone_edit_is_told_once_and_does_not_come_back() {
    on_ui_thread(|| {
        let w = stone_tab(design_refusing_every_edit());
        set_frosted(&w, true);

        let first = stone_flush(&w);
        let told = w.message();
        w.ui.set_toast_visible(false);
        let second = stone_flush(&w);

        assert_eq!(first, 2);
        assert_eq!(told.1, "error");
        assert!(told.0.contains("C2 would come out at 91.00\u{b0}"), "{}", told.0);
        assert!(!effect_waits(&w));
        assert!(!w.ui.global::<SettingsModel>().get_girdle_frosted());
        assert_eq!(solve_state(&w), SolverState::Solved);
        assert_eq!(second, 0);
        assert!(!w.ui.get_toast_visible());
    });
}

#[test]
fn a_resync_gives_the_picture_the_stored_numbers() {
    on_ui_thread(|| {
        let stored = |from: GemMaterial| GemMaterial {
            name: "Index Probe".to_owned(),
            ..from
        };
        let mut design = round_brilliant();
        design.material = MaterialSelection {
            name: Some("Index Probe".to_owned()),
            ..MaterialSelection::none()
        };
        let w = TestWindow::on(design);
        *RenderContext::lock(&w.render_ctx) = RenderContext {
            planes_owner: PlanesOwner::Editor { generation: 1 },
            custom_materials: Arc::new(vec![stored(GemMaterial::sapphire())]),
            material_override: Some(stored(GemMaterial::diamond())),
            material_name: "Index Probe".to_owned(),
            ..RenderContext::default()
        };
        setup_resync_material_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let resync = || w.ui.global::<EditorModel>().invoke_resync_render_material();
        let index = || {
            RenderContext::lock(&w.render_ctx)
                .material_override
                .as_ref()
                .map(material_ri_at_sodium_d)
                .expect("a material is traced")
        };
        let old = || {
            RenderContext::lock(&w.render_ctx).material_override =
                Some(stored(GemMaterial::diamond()));
        };
        let sapphire = material_ri_at_sodium_d(&GemMaterial::sapphire());
        let diamond = material_ri_at_sodium_d(&GemMaterial::diamond());
        let same = |got: f64, wanted: f64| assert!((got - wanted).abs() < 1e-9, "{got} {wanted}");

        resync();
        same(index(), sapphire);
        old();
        let held = w.state.borrow_mut();
        resync();
        drop(held);
        same(index(), diamond);
        w.state.borrow_mut().has_design = false;
        resync();
        same(index(), diamond);
        w.state.borrow_mut().has_design = true;
        let viewport = w.ui.global::<ViewportModel>();
        viewport.set_viewport_material_linked(false);
        resync();
        same(index(), diamond);
        viewport.set_viewport_material_linked(true);
        resync();
        same(index(), sapphire);
    });
}

#[test]
fn a_design_in_use_leaves_the_preview_as_it_is() {
    let state = RefCell::new(EditorState::fresh());
    let ran = Cell::new(0);
    let count = || with_free_state(&state, |_| ran.set(ran.get() + 1));

    let held = state.borrow_mut();
    assert!(!count());
    assert_eq!(ran.get(), 0);
    drop(held);
    assert!(count());
    assert_eq!(ran.get(), 1);
    assert!(state.try_borrow_mut().is_ok());
}

#[test]
fn back_to_design_reports_success_only_when_the_picture_followed() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        setup_back_to_design_callback(&w.ui, &w.state, &w.render_ctx);
        let viewport = w.ui.global::<ViewportModel>();
        let refreshes = Calls::<()>::default();
        let sink = refreshes.sink();
        viewport.on_render_color_refresh(move || sink(()));
        viewport.set_viewport_material_linked(false);

        let held = w.state.borrow_mut();
        viewport.invoke_preview_back_to_design();
        drop(held);
        assert!(!viewport.get_viewport_material_linked());
        assert_eq!(refreshes.take().len(), 0);
        assert_eq!(w.message(), (BUSY_EDIT_TEXT.to_owned(), "error".to_owned()));

        viewport.invoke_preview_back_to_design();
        assert!(viewport.get_viewport_material_linked());
        assert_eq!(refreshes.take().len(), 1);
        assert_eq!(
            w.message(),
            (
                "Back to the design's own material.".to_owned(),
                "info".to_owned()
            )
        );
    });
}

#[test]
fn a_failed_legacy_batch_retries_without_applying_effects_twice() {
    use crate::settings::model::LegacyStoneDefaults;

    let mut state = EditorState::fresh();
    let before = state.design.render_effects;
    let mut legacy = LegacyStoneDefaults {
        effects: StoneRenderEffects {
            girdle_frosted: true,
            ..before
        },
        stone_width_mm: Some(f64::NAN),
    };
    assert!(migrate_legacy_settings(&mut state, &legacy).is_err());
    assert_eq!(state.design.render_effects, before);
    assert!(!state.history().can_undo());
    legacy.stone_width_mm = Some(6.0);
    assert_eq!(
        migrate_legacy_settings(&mut state, &legacy).unwrap(),
        Some(Carried::Size)
    );
    assert_eq!(migrate_legacy_settings(&mut state, &legacy).unwrap(), None);
    assert_eq!(state.history().len_undo(), 1);
    assert_eq!(state.design.render_effects, legacy.effects);
}

#[test]
fn a_carried_look_is_told_apart_from_a_carried_size() {
    use crate::settings::model::LegacyStoneDefaults;

    let plain = StoneRenderEffects::default();
    let frosted = StoneRenderEffects {
        girdle_frosted: true,
        ..plain
    };
    let legacy = |effects, stone_width_mm| LegacyStoneDefaults {
        effects,
        stone_width_mm,
    };
    let carried = |state: &mut EditorState, effects, width| {
        migrate_legacy_settings(state, &legacy(effects, width))
    };

    let mut state = EditorState::fresh();
    assert_eq!(carried(&mut state, frosted, None), Ok(Some(Carried::Look)));

    let mut state = EditorState::fresh();
    assert_eq!(
        carried(&mut state, plain, Some(6.0)),
        Ok(Some(Carried::Size))
    );

    let mut state = EditorState::fresh();
    assert_eq!(
        carried(&mut state, frosted, Some(6.0)),
        Ok(Some(Carried::Size))
    );
    assert_eq!(state.history().len_undo(), 1);
    assert_eq!(carried(&mut state, frosted, Some(6.0)), Ok(None));

    let mut state = EditorState::fresh();
    assert_eq!(carried(&mut state, plain, None), Ok(None));

    let mut state = EditorState::fresh();
    assert!(carried(&mut state, frosted, Some(f64::NAN)).is_err());
    assert_eq!(state.history().len_undo(), 0);
}

/// What the handler says after it carried the earlier settings, and two settings files.
const CARRIED_MESSAGE: &str = "Your earlier stone size and effects were carried onto this design.";
const FROSTED_SETTINGS: &str = "[settings]\ngirdle_frosted = true\n";
const WIDTH_SETTINGS: &str = "[settings]\nstone_width_mm = 6.0\n";

/// A Stone tab over `design` with its last solve filed, and `text` as the settings file
/// installed for this thread.
fn stone_tab_with_settings(
    design: Design,
    text: &str,
) -> (TestWindow, Arc<SettingsPersister>, tempfile::TempDir) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("settings.toml");
    std::fs::write(&path, text).expect("the settings are written");
    let persister = Arc::new(SettingsPersister::load(path).expect("the settings open").0);
    SettingsPersister::install_for_this_thread(&persister);
    let w = stone_tab(design);
    crate::gui::editor::auto_solve::init(
        &w.preview_state,
        &w.solid_last_solved,
        &w.render_ctx,
        &crate::gui::editor::activity::ActivityRegistry::new(&w.ui),
    );
    let st = w.state.borrow();
    if let Ok(masts) = st.design.solve() {
        let held = crate::gui::solid_preview::preview_state::LastSolved::for_design(
            st.current_generation(),
            masts,
            Arc::new(st.design.clone()),
        );
        *w.solid_last_solved.lock().expect("the cache locks") = Some(held);
    }
    drop(st);
    (w, persister, folder)
}

fn open_design(w: &TestWindow) {
    w.ui.global::<EditorModel>().invoke_stone_design_opened();
}

fn migrated(persister: &SettingsPersister) -> bool {
    persister
        .snapshot()
        .settings
        .stone_flags
        .migrated_stone_effects
}

#[test]
fn an_opened_design_takes_the_earlier_stone_settings_once() {
    on_ui_thread(|| {
        let info = (CARRIED_MESSAGE.to_owned(), "info".to_owned());

        let (w, persister, _folder) =
            stone_tab_with_settings(round_brilliant(), FROSTED_SETTINGS);
        let quiet = w.message();
        w.state.borrow_mut().has_design = false;
        open_design(&w);
        assert_eq!(w.message(), quiet);
        assert!(!migrated(&persister));
        assert_eq!(w.state.borrow().history().len_undo(), 0);
        w.state.borrow_mut().has_design = true;
        open_design(&w);
        assert_eq!(w.message(), info);
        assert_ne!(solve_state(&w), SolverState::Stale);
        assert!(migrated(&persister));
        assert_eq!(w.state.borrow().history().len_undo(), 1);

        let (w, persister, _folder) =
            stone_tab_with_settings(round_brilliant(), WIDTH_SETTINGS);
        open_design(&w);
        assert_eq!(w.message(), info);
        assert_eq!(solve_state(&w), SolverState::Stale);
        // No tier is cut to a size, so every row keeps its reading.
        let rows = w.ui.global::<EditorModel>().get_tiers();
        for index in 0..8 {
            let row = slint::Model::row_data(&rows, index).expect("the row exists");
            assert_ne!(row.mast.as_str(), "-", "row {index}");
        }
        assert_eq!(
            w.planned_generation(),
            w.state.borrow().current_generation()
        );
        assert!(migrated(&persister));

        let (w, persister, _folder) =
            stone_tab_with_settings(round_brilliant(), FROSTED_SETTINGS);
        persister.update(|file| file.settings.mark_stone_effects_migrated());
        let quiet = w.message();
        open_design(&w);
        assert_eq!(w.message(), quiet);
        assert_eq!(w.state.borrow().history().len_undo(), 0);
    });
}

#[test]
fn an_opened_design_without_settings_or_with_a_refused_edit_keeps_the_flag() {
    on_ui_thread(|| {
        // This thread has no settings installed.
        let w = stone_tab(round_brilliant());
        let quiet = w.message();
        open_design(&w);
        assert_eq!(w.message(), quiet);
        assert_eq!(w.state.borrow().history().len_undo(), 0);

        let (w, persister, _folder) =
            stone_tab_with_settings(design_refusing_every_edit(), FROSTED_SETTINGS);
        open_design(&w);
        let (message, kind) = w.message();
        assert!(
            message.starts_with(
                "Could not migrate your earlier stone settings. They can be retried on the next open. "
            ),
            "{message}"
        );
        assert_eq!(kind, "error");
        assert!(!migrated(&persister));
    });
}

#[test]
fn only_a_commit_with_the_same_document_epoch_applies() {
    assert!(commit_still_applies(7, 7));
    assert!(!commit_still_applies(7, 8));
}

/// A commit of its own per window.
fn commit_of(state: &Rc<RefCell<EditorState>>) -> EffectsCommit {
    EffectsCommit {
        ui_weak: slint::Weak::default(),
        state: Rc::clone(state),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        epoch: Arc::clone(&state.borrow().design_epoch),
        next_id: Cell::new(0),
        pending: RefCell::new(None),
    }
}

/// `EFFECTS_COMMITS`: each window's commit follows its own document. A new design in
/// one window makes that window's captured request stale and leaves the other's valid, and a
/// window with nothing captured settles at once. (A request cannot be built without a
/// window, so the flush of a captured one is covered by the UI harness rows.)
#[test]
fn two_windows_commit_against_their_own_document_epoch() {
    let first_state = Rc::new(RefCell::new(EditorState::fresh()));
    let second_state = Rc::new(RefCell::new(EditorState::fresh()));
    let (first, second) = (commit_of(&first_state), commit_of(&second_state));
    let first_captured = first.epoch.load(Ordering::Relaxed);
    let second_captured = second.epoch.load(Ordering::Relaxed);
    first_state
        .borrow_mut()
        .replace_wholesale(EditorState::fresh());
    assert!(!commit_still_applies(
        first_captured,
        first.epoch.load(Ordering::Relaxed)
    ));
    assert!(commit_still_applies(
        second_captured,
        second.epoch.load(Ordering::Relaxed)
    ));
    assert_eq!(flush_captured_effects(&first), Settled::Done);
    assert_eq!(flush_captured_effects(&second), Settled::Done);
}

/// `EFFECTS_COMMITS`: two windows each hold a pending request captured at their own
/// epoch; the flush of one writes only into its own document, and only while that window's
/// epoch is unchanged. With one shared epoch the second request would go stale too.
/// (`CapturedEffects` needs a window, so the request's effects are given as plain values.)
#[test]
fn two_windows_flush_only_their_own_pending_request() {
    let first_state = Rc::new(RefCell::new(EditorState::fresh()));
    let second_state = Rc::new(RefCell::new(EditorState::fresh()));
    let (first, second) = (commit_of(&first_state), commit_of(&second_state));
    let first_epoch = first.epoch.load(Ordering::Relaxed);
    let second_epoch = second.epoch.load(Ordering::Relaxed);
    let before = first_state.borrow().design.render_effects;
    let wanted = StoneRenderEffects {
        girdle_frosted: !before.girdle_frosted,
        ..before
    };
    let target = |_: &StoneRenderEffects| wanted;

    // The first window opens another design before its request is flushed.
    first_state
        .borrow_mut()
        .replace_wholesale(EditorState::fresh());
    let stale = apply_effects_request(
        &mut first_state.borrow_mut(),
        first_epoch,
        first.epoch.load(Ordering::Relaxed),
        target,
    );
    assert_eq!(stale, Ok(false));
    assert_eq!(first_state.borrow().design.render_effects, before);

    // The second window's request still applies, and only to its own design.
    let applied = apply_effects_request(
        &mut second_state.borrow_mut(),
        second_epoch,
        second.epoch.load(Ordering::Relaxed),
        target,
    );
    assert_eq!(applied, Ok(true));
    assert_eq!(second_state.borrow().design.render_effects, wanted);
    assert_eq!(first_state.borrow().design.render_effects, before);
}

/// A slider nudge on one design, then another design opens before the debounce fires: the
/// commit must be dropped instead of writing the old slider values into the new design.
#[test]
fn a_stale_commit_is_dropped_after_a_design_switch() {
    let mut state = EditorState::fresh();
    let captured = state.design_epoch.load(Ordering::Relaxed);
    assert!(commit_still_applies(
        captured,
        state.design_epoch.load(Ordering::Relaxed)
    ));
    // An ordinary edit of the same design keeps the commit valid.
    state
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.0),
        })
        .expect("the width applies");
    assert!(commit_still_applies(
        captured,
        state.design_epoch.load(Ordering::Relaxed)
    ));
    // Opening / loading / creating another design replaces the state wholesale.
    state.replace_wholesale(EditorState::fresh());
    assert!(!commit_still_applies(
        captured,
        state.design_epoch.load(Ordering::Relaxed)
    ));
}

/// A refused effects request is over: nothing waits, the controls show the design again and the
/// solved result stays. Only a busy answer keeps the request.
#[test]
fn a_refused_effects_request_is_finished() {
    assert!(ends_request(&Settled::Done));
    assert!(ends_request(&Settled::Refused));
    assert!(!ends_request(&Settled::Busy));

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let mut commit = commit_of(&state);
        commit.ui_weak = ui.as_weak();
        let request = |ui: &MainWindow| EffectsRequest {
            id: 1,
            epoch: 0,
            effects: stone_effects::CapturedEffects::read(ui),
        };
        *commit.pending.borrow_mut() = Some(request(&ui));
        stone_effects::mark_live_edit_pending(&ui);
        ui.global::<SettingsModel>().set_girdle_frosted(true);
        ui.global::<EditorModel>().set_solve_state(SolverState::Solved);
        let before = state.borrow().design.render_effects;

        let outcome = land_effects(
            &commit,
            &ui,
            state.borrow_mut(),
            &before,
            Err("The stone refuses this.".to_owned()),
        );
        assert_eq!(outcome, Settled::Refused);
        assert!(commit.pending.borrow().is_none());
        assert!(!ui.global::<EditorModel>().get_live_effect_edit_pending());
        assert!(!ui.global::<SettingsModel>().get_girdle_frosted());
        assert_eq!(
            ui.global::<EditorModel>().get_solve_state(),
            SolverState::Solved
        );
        assert_eq!(ui.get_toast_message().as_str(), "The stone refuses this.");
        assert_eq!(ui.get_toast_type().as_str(), "error");
        assert_eq!(state.borrow().history().len_undo(), 0);
        assert_eq!(flush_captured_effects(&commit), Settled::Done);

        *commit.pending.borrow_mut() = Some(request(&ui));
        ui.global::<CrystalAxisModel>().set_dragging(true);
        assert_eq!(flush_captured_effects(&commit), Settled::Busy);
        assert!(commit.pending.borrow().is_some());
    });
}
