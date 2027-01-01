//! Tests of the edit dialog's wiring.

use super::{
    super::{
        naming::NameTemplates,
        save::{EditDeps, install_deps},
        save_gates::SaveGates,
        seed::{SESSION, Seed, edit_from_controls, write_controls},
        tests_kept::sapphire_video_seed,
        tests_save::{db, reload, still_job, store, video_seed},
    },
    OPENING, StatusFlag, analyse, close, land_opened, measurement_for, ray_material_note,
    rename_from_template,
};
use crate::{
    JobEditModel, MainWindow, MessageModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, Question},
        window_local,
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma::{
    optics::{inclusions::spec::InclusionSpec, materials::GemMaterial},
    renderer::whitted,
};
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_render_jobs::edit::EditRefusal;
use pleochroma_vault::db::sqlite::{Database, RenderJobState};
use slint::{ComponentHandle as _, Model as _};
use std::sync::{Arc, Mutex, atomic::Ordering};

/// A library with two stills, "out/a.png" and "out/b.png", behind installed edit handles; the
/// seed of the first, the templates of the settings and the folder they live in.
fn installed() -> (Seed, NameTemplates, tempfile::TempDir) {
    let library: Database = db();
    let first = store(&library, &still_job("out/a.png"));
    store(&library, &still_job("out/b.png"));
    let (meta, job) = reload(&library, first);
    let seed = video_seed(&meta, job);
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings_store = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let templates = NameTemplates::of(&settings_store.snapshot().settings);
    install_deps(EditDeps {
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        settings_store,
    });
    (seed, templates, temp)
}

#[test]
fn an_opened_job_is_judged_when_it_arrives() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (_, _, _temp) = installed();
        let library = db();
        let id = store(&library, &still_job("out/a.png"));
        let (meta, job) = reload(&library, id);
        let model = ui.global::<JobEditModel>();
        let message = ui.global::<MessageModel>();
        let open = || land_opened(&ui, id, Ok(Ok((meta.clone(), job.clone()))), |_| ());
        let gone = || Ok(Err("This job no longer exists.".to_owned()));

        open();
        assert!(model.get_open());
        assert_eq!(model.get_title(), "Job 1");
        assert!(SESSION.with(|cell| cell.as_ref().is_some_and(|seed| seed.id == id)));
        close(&ui);

        let mut running = meta.clone();
        running.state = RenderJobState::Running;
        land_opened(&ui, id, Ok(Ok((running, job.clone()))), |_| ());
        assert!(!model.get_open());
        assert_eq!(message.get_text(), EditRefusal::RUNNING_SENTENCE);
        assert_eq!(message.get_kind(), "info");

        land_opened(&ui, id, gone(), |_| ());
        assert_eq!(message.get_text(), "This job no longer exists.");
        assert_eq!(message.get_kind(), "error");

        land_opened(&ui, id, Err(Lost::Panicked), |_| ());
        assert_eq!(
            message.get_text(),
            Lost::Panicked.sentence("The job could not be opened")
        );

        open();
        land_opened(&ui, id, gone(), close);
        assert!(!model.get_open());

        let mut own = job.clone();
        own.scene.material.name = "My Own Stone".to_owned();
        land_opened(&ui, id, Ok(Ok((meta.clone(), own))), |_| ());
        assert_eq!(
            model.get_materials().row_data(0).as_deref(),
            Some("My Own Stone")
        );

        let asked = OPENING.with(Question::ask);
        close(&ui);
        assert!(!asked.still_wanted());
        window_local::release_all();
    });
}

#[test]
fn rename_from_template_says_why_it_does_not_rename() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (seed, templates, _temp) = installed();
        let mut sized = seed.job.clone();
        sized.scene.width = 64;
        sized.scene.height = 48;
        write_controls(&ui, &seed.controls);
        SESSION.set(Some(seed));
        let model = ui.global::<JobEditModel>();
        let before = model.get_file_name();

        model.set_size_preset(2);
        model.set_custom_width(8);
        model.set_custom_height(8);
        rename_from_template(&ui);
        let message = model.get_message();
        assert!(message.contains("Minimum export size"), "{message}");
        assert_eq!(model.get_file_name(), before);

        model.set_custom_width(64);
        model.set_custom_height(48);
        rename_from_template(&ui);
        assert_eq!(model.get_file_name().as_str(), templates.name_of(&sized));
        assert_eq!(model.get_message(), "");
        window_local::release_all();
    });
}

#[test]
fn a_measurement_is_asked_for_once_and_for_all_four_axes() {
    let mut seed = sapphire_video_seed(2);
    let edit = edit_from_controls(&seed, &seed.controls.clone()).expect("an edit");
    let request = measurement_for(&mut seed, &edit)
        .expect("the basis builds")
        .expect("a measurement is asked for");
    assert_eq!(request.axes, [0, 1, 2, 3]);
    assert!(!request.stop.load(Ordering::Relaxed));
    assert_eq!(request.basis.scene.material.name, "Sapphire");
    let video = request.basis.video().expect("a video");
    assert_eq!(video.axes_iter().collect::<Vec<_>>(), [2]);
    assert_eq!(video.overlay.count(), 0);

    assert!(matches!(measurement_for(&mut seed, &edit), Ok(None)));
    assert!(seed.curves.accept(request.ticket, Err("x".to_string())));
    assert_eq!(
        measurement_for(&mut seed, &edit).err().as_deref(),
        Some("The tilt curves could not be measured: x")
    );
}

#[test]
fn a_measurement_that_cannot_start_is_a_refusal() {
    let mut seed = sapphire_video_seed(2);
    let width = seed.job.scene.width;
    let now = seed.controls.clone();

    // The job breaks a rule, so the request itself fails.
    seed.job.scene.width = 4;
    let (status, request, _) = analyse(&mut seed, &now, false);
    assert!(request.is_none());
    assert_eq!(
        status.gates,
        SaveGates {
            save: false,
            save_as_new: false
        }
    );
    assert!(!status.flags.has(StatusFlag::Measuring));
    assert!(
        status.message.contains("picture size"),
        "{}",
        status.message
    );

    seed.job.scene.width = width;
    let (status, request, _) = analyse(&mut seed, &now, false);
    assert!(request.is_some());
    assert!(status.flags.has(StatusFlag::Measuring));
    assert_eq!(status.message, "");

    let (status, request, _) = analyse(&mut seed, &now, false);
    assert!(request.is_none(), "a running measurement is not asked twice");
    assert!(status.flags.has(StatusFlag::Measuring));
}

fn silk_effects() -> SceneEffects {
    SceneEffects {
        inclusions: Some(InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.35,
            turn_deg: None,
            sheen: None,
            color: None,
        }),
        ..SceneEffects::default()
    }
}

/// The render-job editor's note under the material combo of a Ray-Traced job is the
/// notice of `whitted::approximation_notice` for the new material with the job's effects, the
/// same sentence the render thread shows. A caller that reads the unmodified material or
/// drops the effects loses the silk and the double-refraction words; a clear stone with no
/// effects gets the sentence that the effects stay as they are.
#[test]
fn the_render_job_editor_shows_the_ray_traced_notice() {
    let sapphire = GemMaterial::sapphire();
    let effects = silk_effects();
    let note = ray_material_note(&sapphire, &effects);
    let traced = effects.apply_to_material(&sapphire);
    let expected = whitted::approximation_notice(&whitted::approximations(
        &traced,
        &effects.surface_scene(&effects.surfaces()),
    ))
    .expect("a silky sapphire loses features under Ray-Traced");
    assert_eq!(note, expected);
    assert!(note.starts_with("Ray-Traced leaves out "), "{note}");
    assert!(note.contains("inclusions"), "{note}");
    assert!(note.contains("double refraction"), "{note}");
    let clear = GemMaterial::new_custom("clear cubic", 1.57, 0.0, 0.0, [0.0; 3]);
    assert_eq!(
        ray_material_note(&clear, &SceneEffects::default()),
        "The job's effects stay as they are."
    );
}
