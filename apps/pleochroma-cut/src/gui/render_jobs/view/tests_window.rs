//! Tests of a job view in the real window, and the fixture they share.

use super::{
    load::{
        LOADING, Ready, VIEW_LOCKED_BY_GUIDE, apply_to_context, hdr_landed, land_load,
        load_job_view, look_from_job, show_controls,
    },
    session::{
        self, ControlsLook, EndReason, HdrState, Loaded, begin_hdr_choice, finish_hdr_choice,
        mark_row_changed,
    },
    tests_hdr::mapped_job,
    tests_store::{reload, store},
    tests_view::{job_from, lit_context},
};
use crate::{
    CrystalAxisModel, EditorModel, GuideAllow, GuideModel, GuideStepData, MainWindow,
    MessageModel, RenderEffectsModel, RenderJobsModel, SettingsModel, SolidPreviewModel,
    ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        background::{Lost, Question},
        editor::{BUSY_EDIT_TEXT, JOB_OWNS_VIEW, push_viewport_owner},
        refresh_material_options,
        render::{
            design_lighting,
            material::{
                ExplicitApply, JOB_KEEPS_MATERIAL, apply_explicit_material,
                setup_material_changed_callback,
            },
            stone_effects::{effects_from_controls, push_effects_to_controls},
        },
        render_jobs::edit::{
            load::load_from,
            save::{EditDeps, install_deps},
        },
        startup_settings::{find_option_index, push_quality_controls, show_traced_material},
        window_local::release_all,
    },
    settings::{SettingsFile, SettingsPersister, model::QualityPreset},
};
use pleochroma::{
    optics::inclusions::bragg::StructureSpec,
    render_setup::{StonePose, inclusion_scale},
};
use pleochroma_cut_core::{
    EdgeAbrasionEffects, InclusionEffects, StoneRenderEffects, StructureEffects,
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_render_jobs::RenderJobFile;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex, PoisonError};
use tempfile::TempDir;

/// A window that shows the view of a job as job 7, with an in-memory library and settings of
/// its own.
pub(in crate::gui::render_jobs) struct Shown {
    pub(in crate::gui::render_jobs) ui: MainWindow,
    pub(in crate::gui::render_jobs) ctx: Arc<Mutex<RenderContext>>,
    pub(in crate::gui::render_jobs) db: Arc<Mutex<Database>>,
    pub(super) loaded: Loaded,
    _settings: TempDir,
}

/// Shows the view of `job` in a new window, as Load Job View does without the lighting session.
/// Call it on a UI thread, and release the window state at the end of the test.
pub(in crate::gui::render_jobs) fn shown_view(job: &RenderJobFile) -> Shown {
    let ui = MainWindow::new().expect("the window builds");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let db = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("the vault opens"),
    ));
    let temp = tempfile::tempdir().expect("a settings folder");
    let settings_store = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    SettingsPersister::install_for_this_thread(&settings_store);
    install_deps(EditDeps {
        render_ctx: Arc::clone(&ctx),
        settings_store,
    });
    let library = db.lock().unwrap_or_else(PoisonError::into_inner);
    let mut id = 0;
    for _ in 0..7 {
        id = store(&library, job);
    }
    assert_eq!(id, 7);
    let (meta, _) = reload(&library, id);
    drop(library);

    session::install(&ui, &ctx);
    let look = look_from_job(job, id);
    let mut live = RenderContext::lock(&ctx);
    let loaded = session::begin(
        &ui,
        &mut live,
        id,
        meta.revision,
        Arc::new(job.clone()),
    );
    assert!(apply_to_context(&mut live, id, job, &look));
    drop(live);
    push_viewport_owner(&ui, PlanesOwner::Job { job_id: id });
    session::publish_banner(&ui, id, "Job 7", "", &[]);
    Shown {
        ui,
        ctx,
        db,
        loaded,
        _settings: temp,
    }
}

/// Puts the guide on a step that locks the view tabs.
pub(super) fn lock_view_tabs(ui: &MainWindow) {
    let step = GuideStepData {
        allow: GuideAllow {
            view_tabs: false,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    };
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_step_index(0);
    guide.set_open(true);
}

#[test]
fn the_end_of_a_job_view_asks_for_a_new_framing_once() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        assert_eq!(shown.loaded.id, 7);
        let row = reload(
            &shown.db.lock().unwrap_or_else(PoisonError::into_inner),
            shown.loaded.id,
        );
        assert_eq!(row.0.job_id, 7);
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        shown
            .ui
            .global::<SolidPreviewModel>()
            .on_viewport_resized(move || sink(()));
        let viewport = shown.ui.global::<ViewportModel>();
        assert_eq!(
            RenderContext::lock(&shown.ctx).planes_owner,
            PlanesOwner::Job { job_id: 7 }
        );
        assert_eq!(viewport.get_view_owner(), 3);

        session::end(&shown.ui, EndReason::BackToMyView);
        assert_eq!(calls.take().len(), 1);
        let own = RenderContext::default();
        let live = RenderContext::lock(&shown.ctx);
        assert_eq!(live.planes_owner, PlanesOwner::Builtin);
        assert_eq!(live.distance.to_bits(), own.distance.to_bits());
        assert_eq!(live.frame_shift.to_bits(), own.frame_shift.to_bits());
        drop(live);
        assert_eq!(shown.ui.global::<RenderJobsModel>().get_job_view_id(), -1);
        assert_eq!(viewport.get_view_owner(), 0);

        session::end(&shown.ui, EndReason::BackToMyView);
        assert_eq!(calls.take(), [] as [(); 0]);
        release_all();
    });
}

/// The place of `name` in the window's material list.
fn place(ui: &MainWindow, name: &str) -> i32 {
    find_option_index(&ui.global::<ViewportModel>().get_material_options(), name)
        .expect("the list holds the material")
}

/// The material the settings remember for library designs.
fn remembered_material() -> String {
    SettingsPersister::installed_for_this_thread()
        .expect("the fixture installs it")
        .snapshot()
        .settings
        .selected_material
}

#[test]
fn a_material_pick_leaves_the_picture_of_a_job_alone() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        refresh_material_options(&shown.ui, &[]);
        setup_material_changed_callback(&shown.ui, &shown.ctx);
        let viewport = shown.ui.global::<ViewportModel>();
        let messages = shown.ui.global::<MessageModel>();
        let held = |ctx: &Arc<Mutex<RenderContext>>| {
            let ctx = RenderContext::lock(ctx);
            (
                ctx.material_name.clone(),
                ctx.material_override.clone(),
                ctx.job_fluorescence.clone(),
                ctx.job_material_width,
            )
        };
        let before = held(&shown.ctx);
        let index = viewport.get_selected_material_index();
        let remembered = remembered_material();
        assert_eq!(viewport.get_view_owner(), JOB_OWNS_VIEW);

        viewport.invoke_library_material_chosen("Quartz".into());
        assert_eq!(held(&shown.ctx), before);
        assert_eq!(before.0, "Sapphire");
        assert!(before.1.is_some());
        assert_eq!(viewport.get_selected_material_index(), index);
        assert_eq!(remembered_material(), remembered);
        assert_eq!(messages.get_text().as_str(), JOB_KEEPS_MATERIAL);
        assert_eq!(messages.get_kind().as_str(), "info");

        messages.invoke_dismiss_newest();
        push_viewport_owner(&shown.ui, PlanesOwner::Catalogue { entry_id: 1 });
        viewport.invoke_library_material_chosen("Quartz".into());
        let after = held(&shown.ctx);
        assert_eq!(after.0, "Quartz");
        assert_eq!(after.1, None);
        assert_eq!(
            viewport.get_selected_material_index(),
            place(&shown.ui, "Quartz")
        );
        assert_eq!(remembered_material(), "Quartz");
        assert_eq!(
            messages.get_text().as_str(),
            "Showing this library design as Quartz. The design is not changed."
        );

        messages.invoke_dismiss_newest();
        push_viewport_owner(&shown.ui, PlanesOwner::Editor { generation: 1 });
        viewport.invoke_library_material_chosen("Ruby".into());
        assert_eq!(held(&shown.ctx).0, "Quartz");
        assert!(!messages.get_visible());
        release_all();
    });
}

#[test]
fn an_explicit_apply_goes_where_its_answer_says() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        refresh_material_options(&shown.ui, &[]);
        let viewport = shown.ui.global::<ViewportModel>();
        let messages = shown.ui.global::<MessageModel>();
        let apply = |code: i32, name: &str| {
            shown
                .ui
                .global::<EditorModel>()
                .on_apply_named_material(move |_, _| code);
            messages.invoke_dismiss_newest();
            apply_explicit_material(&shown.ui, name, None)
        };
        let index = viewport.get_selected_material_index();
        let remembered = remembered_material();

        assert_eq!(apply(3, "Quartz"), ExplicitApply::Job);
        assert_eq!(viewport.get_selected_material_index(), index);
        assert_eq!(remembered_material(), remembered);
        assert_eq!(messages.get_text().as_str(), JOB_KEEPS_MATERIAL);
        assert_eq!(messages.get_kind().as_str(), "info");

        assert_eq!(apply(2, "Quartz"), ExplicitApply::Busy);
        assert_eq!(viewport.get_selected_material_index(), index);
        assert_eq!(remembered_material(), remembered);
        assert!(!messages.get_visible());

        assert_eq!(apply(0, "Ruby"), ExplicitApply::Design);
        assert_eq!(
            viewport.get_selected_material_index(),
            place(&shown.ui, "Ruby")
        );
        assert_eq!(remembered_material(), remembered);
        assert!(!messages.get_visible());

        assert_eq!(apply(1, "Quartz"), ExplicitApply::Library);
        assert_eq!(
            viewport.get_selected_material_index(),
            place(&shown.ui, "Quartz")
        );
        assert_eq!(remembered_material(), "Quartz");
        assert!(!messages.get_visible());

        assert_eq!(apply(0, "No Such Material"), ExplicitApply::Design);
        assert_eq!(viewport.get_selected_material_index(), -1);
        assert_eq!(
            viewport.get_view_material_name().as_str(),
            "No Such Material"
        );
        release_all();
    });
}

#[test]
fn the_controls_of_the_quality_come_back_together() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let store =
            SettingsPersister::installed_for_this_thread().expect("the fixture installs it");
        design_lighting::setup_design_lighting_callbacks(&shown.ui, &shown.ctx, &store);
        let pick = |preset: QualityPreset| {
            store.update(|file| file.settings.select_quality_preset(preset));
            push_quality_controls(&shown.ui, &store.snapshot().settings);
        };
        let settings = shown.ui.global::<SettingsModel>();
        let controls = || {
            (
                settings.get_target_samples_count(),
                settings.get_resolution_width(),
                settings.get_resolution_height(),
                settings.get_bounce_count(),
                settings.get_quality_preset_index(),
            )
        };
        let stored = || {
            let held = store.snapshot().settings;
            (
                held.target_samples,
                held.render_width,
                held.render_height,
                held.max_bounces,
                held.quality_preset,
            )
        };

        pick(QualityPreset::Draft);
        assert!(design_lighting::hold_for_job_view(&shown.ui));
        pick(QualityPreset::High);
        design_lighting::release_job_view(&shown.ui);
        assert_eq!(controls(), (64, 640, 480, 12, QualityPreset::Draft.index()));
        assert_eq!(stored(), (64, 640, 480, 12, QualityPreset::Draft));
        assert!(!design_lighting::job_view_held());

        pick(QualityPreset::High);
        design_lighting::release_job_view(&shown.ui);
        assert_eq!(
            controls(),
            (1024, 1280, 720, 24, QualityPreset::High.index())
        );
        assert_eq!(stored(), (1024, 1280, 720, 24, QualityPreset::High));
        release_all();
    });
}

#[test]
fn the_material_comes_back_by_name_when_the_list_moved() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let viewport = ui.global::<ViewportModel>();
        let list = |names: &[&str]| {
            viewport.set_material_options(ModelRc::new(VecModel::from(
                names
                    .iter()
                    .copied()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )));
        };
        list(&["Quartz", "Sapphire"]);
        show_traced_material(&ui, "Sapphire");
        let look = ControlsLook::read(&ui, StonePose::default());

        list(&["Aaa First", "Quartz", "Sapphire"]);
        look.write(&ui);
        assert_eq!(viewport.get_selected_material_index(), 2);
        assert_eq!(viewport.get_view_material_name().as_str(), "Sapphire");
        assert_eq!(viewport.get_traced_material_name().as_str(), "Sapphire");
        assert_eq!(viewport.get_job_material_name().as_str(), "");

        list(&["Aaa First", "Quartz"]);
        look.write(&ui);
        assert_eq!(viewport.get_selected_material_index(), -1);
        assert_eq!(viewport.get_view_material_name().as_str(), "Sapphire");
        assert_eq!(viewport.get_job_material_name().as_str(), "");
        release_all();
    });
}

#[test]
fn the_end_of_a_job_view_names_the_designs_material_again() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let calls = Calls::<bool>::default();
        let sink = calls.sink();
        let ctx = Arc::clone(&shown.ctx);
        shown
            .ui
            .global::<EditorModel>()
            .on_resync_render_material(move || sink(ctx.try_lock().is_ok()));

        session::end(&shown.ui, EndReason::BackToMyView);
        assert_eq!(calls.take(), [true]);

        let mut live = RenderContext::lock(&shown.ctx);
        let _loaded = session::begin(
            &shown.ui,
            &mut live,
            shown.loaded.id,
            shown.loaded.revision,
            Arc::new(job),
        );
        drop(live);
        session::end(&shown.ui, EndReason::DesignOpened);
        assert_eq!(calls.take(), [true]);

        session::end(&shown.ui, EndReason::BackToMyView);
        assert_eq!(calls.take(), [] as [bool; 0]);
        release_all();
    });
}

/// Effects on every control: haze, a turned axis with a Second Axis, silk, play-of-color and
/// abraded edges.
fn every_effect() -> StoneRenderEffects {
    let structure = StructureSpec::default_for("Labradorite").expect("known structure");
    StoneRenderEffects {
        inclusion_sigma_s: 0.5,
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        c_axis_second_azimuth_deg: Some(50.0),
        inclusions: InclusionEffects::of_preset("Fine Silk"),
        structure: Some(StructureEffects::from_spec(&structure)),
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.02,
            alpha: 0.4,
            halo_rq_nm: 25.0,
        },
        ..StoneRenderEffects::default()
    }
}

#[test]
fn the_stone_tab_shows_the_jobs_effects_and_then_the_cutters_own() {
    on_ui_thread(|| {
        let (plain, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&plain);
        let ui = &shown.ui;
        let settings = ui.global::<SettingsModel>();
        let groups = ui.global::<RenderEffectsModel>();
        let axis = ui.global::<CrystalAxisModel>();
        push_effects_to_controls(ui, &every_effect());
        settings.set_c_axis_override_available(true);
        let own = ControlsLook::read(ui, StonePose::default());
        let show = |job: &RenderJobFile| {
            let look = look_from_job(job, 3);
            show_controls(ui, &look, &look.material.name);
        };

        show(&plain);
        assert_eq!(settings.get_inclusion_sigma_s().to_bits(), 0.0_f32.to_bits());
        assert!(!settings.get_c_axis_override_enabled());
        assert_eq!(groups.get_inclusion_preset().as_str(), "");
        assert!(!groups.get_structure_on());
        assert_eq!(groups.get_edge_width().to_bits(), 0.0_f32.to_bits());

        let mut hazy = lit_context("Sapphire", 0.3);
        hazy.inclusion_sigma_s = 0.2;
        show(&job_from(hazy).0);
        assert_eq!(settings.get_inclusion_sigma_s().to_bits(), 0.2_f32.to_bits());
        assert_eq!(
            settings.get_inclusion_position().to_bits(),
            inclusion_scale::sigma_s_to_position(0.2).to_bits()
        );

        show(&job_from(lit_context("Diamond", 0.3)).0);
        assert!(!settings.get_c_axis_override_available());

        settings.set_inclusion_sigma_s(0.9);
        axis.set_second_deg(10.0);
        own.write(ui);
        assert_eq!(
            effects_from_controls(ui, &StoneRenderEffects::default()),
            own.effects
        );
        assert_eq!(axis.get_second_deg().to_bits(), 50.0_f32.to_bits());
        assert!(settings.get_c_axis_override_available());

        // A turn the Second Axis does not use yet stays on its control.
        push_effects_to_controls(
            ui,
            &StoneRenderEffects {
                c_axis_second_azimuth_deg: None,
                ..every_effect()
            },
        );
        axis.set_second_deg(50.0);
        let unset = ControlsLook::read(ui, StonePose::default());
        show(&plain);
        unset.write(ui);
        assert!(!axis.get_second_set());
        assert_eq!(axis.get_second_deg().to_bits(), 50.0_f32.to_bits());
        release_all();
    });
}

#[test]
fn a_map_that_arrives_after_an_orbit_is_shown() {
    on_ui_thread(|| {
        let (job, map, path) = mapped_job("landing");
        let answer = || Ok((Arc::clone(&map), path.to_string_lossy().into_owned()));
        let notes = |ui: &MainWindow| {
            ui.global::<RenderJobsModel>()
                .get_job_view_notes()
                .iter()
                .map(|note| note.to_string())
                .collect::<Vec<_>>()
        };

        let shown = shown_view(&job);
        let ui = &shown.ui;
        let asked = shown.loaded.clone();
        assert_eq!(asked.hdr, HdrState::Pending);
        RenderContext::lock(&shown.ctx).yaw += 0.7;
        assert!(hdr_landed(ui, &asked, answer()));
        assert_eq!(session::loaded().expect("a view").hdr, HdrState::Verified);
        assert_eq!(notes(ui), [] as [String; 0]);
        assert!(ui.global::<RenderJobsModel>().get_job_view_can_update());

        let shown = shown_view(&job);
        let ui = &shown.ui;
        let sentence = "The HDR map loft.hdr is missing.";
        assert!(hdr_landed(ui, &shown.loaded, Err(sentence.into())));
        assert_eq!(session::loaded().expect("a view").hdr, HdrState::Unresolved);
        assert_eq!(notes(ui), [sentence, "The view uses its current lighting."]);

        let shown = shown_view(&job);
        let ui = &shown.ui;
        session::hdr_chosen(ui, false);
        assert!(!hdr_landed(ui, &shown.loaded, answer()));
        assert_eq!(session::loaded().expect("a view").hdr, HdrState::Removed);
        assert_eq!(notes(ui), [] as [String; 0]);

        let shown = shown_view(&job);
        let ui = &shown.ui;
        session::end(ui, EndReason::BackToMyView);
        assert!(!hdr_landed(ui, &shown.loaded, answer()));
        assert_eq!(ui.global::<RenderJobsModel>().get_job_view_id(), -1);
        assert_eq!(notes(ui), [] as [String; 0]);
        let _ = std::fs::remove_file(&path);
        release_all();
    });
}

#[test]
fn a_picked_map_counts_until_a_newer_choice() {
    on_ui_thread(|| {
        let (job, _, path) = mapped_job("picked");
        let shown = shown_view(&job);
        let ui = &shown.ui;
        session::set_hdr(&shown.loaded, HdrState::Verified);
        let hdr = || session::loaded().expect("a view").hdr;
        let reason = || {
            ui.global::<RenderJobsModel>()
                .get_job_view_update_reason()
                .to_string()
        };

        let choice = begin_hdr_choice(ui).expect("a view");
        assert_eq!(reason(), "Checking the HDR map of this job...");
        RenderContext::lock(&shown.ctx).yaw += 0.7;
        assert!(finish_hdr_choice(ui, &choice, true));
        assert_eq!(hdr(), HdrState::Replaced);

        session::set_hdr(&session::loaded().expect("a view"), HdrState::Verified);
        let choice = begin_hdr_choice(ui).expect("a view");
        assert!(finish_hdr_choice(ui, &choice, false));
        assert_eq!(hdr(), HdrState::Verified);

        let first = begin_hdr_choice(ui).expect("a view");
        let second = begin_hdr_choice(ui).expect("a view");
        assert!(!finish_hdr_choice(ui, &first, true));
        assert_eq!(hdr(), HdrState::Pending);
        assert!(finish_hdr_choice(ui, &second, true));
        assert_eq!(hdr(), HdrState::Replaced);

        session::end(ui, EndReason::BackToMyView);
        assert!(begin_hdr_choice(ui).is_none());
        let _ = std::fs::remove_file(&path);
        release_all();
    });
}

#[test]
fn a_changed_row_is_remembered_beside_the_map() {
    on_ui_thread(|| {
        let (job, map, path) = mapped_job("changed");
        let shown = shown_view(&job);
        let ui = &shown.ui;
        mark_row_changed(&shown.loaded);
        let answer = Ok((Arc::clone(&map), path.to_string_lossy().into_owned()));
        assert!(hdr_landed(ui, &shown.loaded, answer));
        let view = session::loaded().expect("a view");
        assert!(view.row_changed);
        assert_eq!(view.hdr, HdrState::Verified);
        assert!(!ui.global::<RenderJobsModel>().get_job_view_can_update());

        let mut live = RenderContext::lock(&shown.ctx);
        let fresh = session::begin(
            ui,
            &mut live,
            shown.loaded.id,
            shown.loaded.revision,
            Arc::new(job),
        );
        drop(live);
        assert!(!fresh.row_changed);
        mark_row_changed(&shown.loaded);
        assert!(!session::loaded().expect("a view").row_changed);
        let _ = std::fs::remove_file(&path);
        release_all();
    });
}

#[test]
fn a_job_that_lands_is_shown_or_told() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let ui = &shown.ui;
        let store =
            SettingsPersister::installed_for_this_thread().expect("the fixture installs it");
        design_lighting::setup_design_lighting_callbacks(ui, &shown.ctx, &store);
        let ready = || {
            let library = shown.db.lock().unwrap_or_else(PoisonError::into_inner);
            let (meta, job) = load_from(&library, 7).expect("the job loads");
            let look = look_from_job(&job, 7);
            Ready {
                meta,
                job: Arc::new(job),
                look,
            }
        };
        let jobs = ui.global::<RenderJobsModel>();
        let messages = ui.global::<MessageModel>();
        let owner = || RenderContext::lock(&shown.ctx).planes_owner;

        jobs.set_pick_view_mode(true);
        jobs.set_panel_open(true);
        land_load(ui, Ok(Ok(ready())));
        assert_eq!(jobs.get_job_view_id(), 7);
        assert_eq!(
            jobs.get_job_view_title().as_str(),
            "Showing the view of job 7"
        );
        assert_eq!(
            jobs.get_job_view_subtitle().as_str(),
            "Pentalume \u{b7} Sapphire"
        );
        assert_eq!(owner(), PlanesOwner::Job { job_id: 7 });
        assert!(!jobs.get_pick_view_mode());
        assert!(!jobs.get_panel_open());

        session::end(ui, EndReason::BackToMyView);
        let own = owner();
        let told = |text: &str, kind: &str| {
            assert_eq!(messages.get_text().as_str(), text);
            assert_eq!(messages.get_kind().as_str(), kind);
            assert_eq!(jobs.get_job_view_id(), -1);
            assert_eq!(owner(), own);
        };

        land_load(ui, Ok(Err("This job no longer exists.".into())));
        told("This job no longer exists.", "error");

        land_load(ui, Err(Lost::Closed));
        told(&Lost::Closed.sentence("The job could not be read"), "error");

        lock_view_tabs(ui);
        land_load(ui, Ok(Ok(ready())));
        told(VIEW_LOCKED_BY_GUIDE, "info");

        ui.global::<GuideModel>().set_open(false);
        ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| true);
        land_load(ui, Ok(Ok(ready())));
        told(BUSY_EDIT_TEXT, "warning");

        let other = MainWindow::new().expect("the window builds");
        land_load(&other, Ok(Ok(ready())));
        let said = other.global::<MessageModel>();
        assert_eq!(said.get_text().as_str(), "The live view is not ready.");
        assert_eq!(said.get_kind().as_str(), "error");
        assert_eq!(other.global::<RenderJobsModel>().get_job_view_id(), -1);
        assert_eq!(owner(), own);
        release_all();
    });
}

#[test]
fn a_press_that_cannot_load_asks_nothing() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let ui = &shown.ui;
        let messages = ui.global::<MessageModel>();
        let asked = LOADING.with(Question::ask);

        load_job_view(ui, 0);
        assert!(!messages.get_visible());

        let other = MainWindow::new().expect("the window builds");
        load_job_view(&other, 7);
        let said = other.global::<MessageModel>();
        assert_eq!(said.get_text().as_str(), "The live view is not ready.");
        assert_eq!(said.get_kind().as_str(), "error");

        ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| true);
        load_job_view(ui, 7);
        assert_eq!(messages.get_text().as_str(), BUSY_EDIT_TEXT);
        assert_eq!(messages.get_kind().as_str(), "warning");

        lock_view_tabs(ui);
        load_job_view(ui, 7);
        assert_eq!(messages.get_text().as_str(), VIEW_LOCKED_BY_GUIDE);
        assert_eq!(messages.get_kind().as_str(), "info");
        assert!(asked.still_wanted());
        release_all();
    });
}

#[test]
fn an_opened_design_gives_up_a_load_that_is_on_its_way() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let ui = &shown.ui;
        session::end(ui, EndReason::BackToMyView);

        let first = LOADING.with(Question::ask);
        session::end(ui, EndReason::DesignOpened);
        assert!(!first.still_wanted());

        let second = LOADING.with(Question::ask);
        session::end(ui, EndReason::EditorEdit);
        assert!(second.still_wanted());
        release_all();
    });
}

#[test]
fn a_guide_step_of_the_fixture_locks_the_view_tabs() {
    on_ui_thread(|| {
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        let shown = shown_view(&job);
        let guide = shown.ui.global::<GuideModel>();
        assert!(guide.invoke_allows_view_tabs());
        lock_view_tabs(&shown.ui);
        assert!(!guide.invoke_allows_view_tabs());
        release_all();
    });
}
