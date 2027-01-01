//! Tests of the HDR states of a render-job view: every transition as a table, and what an update
//! captured in each state does with the job's frozen map and the live one.

use super::{
    capture::capture_update,
    hdr_state::{after_choice, choice_end, choice_previous, landed},
    load::{apply_exact_light, apply_to_context, look_from_job},
    session::{self, HdrState, begin, loaded},
    tests_view::{job_from, lit_context},
};
use crate::{
    MainWindow, ViewportModel,
    bridge::{remote::hdr_asset::load_hdr_file, render_thread::RenderContext},
    gui::{
        render::{
            env_map_callbacks::setup_environment_map_callbacks,
            lighting_presets::setup_lighting_preset_callbacks,
        },
        solid_preview::preview_state::{NullSink, SolidPreviewState},
        view_modes::EditViewMode,
    },
    settings::{
        LightingPreset, SettingsFile, SettingsPersister,
        model::{PresetFlags, built_in_presets},
    },
};
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_net::messages::hash_hex;
use pleochroma_render_jobs::{RenderJobFile, job::HdrSource};
use slint::{ComponentHandle as _, SharedString};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// A map is used only while its choice is the newest of the same view: a newer choice or a new
/// view (generation) leaves an old stamp stale.
#[test]
fn a_map_stamp_is_current_only_until_a_newer_choice_or_view() {
    use super::session::{map_choice_is_current, map_stamp_is_current, next_map_choice};
    assert!(map_stamp_is_current((3, 7), (3, 7)), "the current choice");
    assert!(
        !map_stamp_is_current((3, 7), (3, 8)),
        "superseded by a newer choice"
    );
    assert!(!map_stamp_is_current((3, 7), (4, 7)), "the view changed");
    let first = next_map_choice();
    assert!(map_choice_is_current(first));
    let second = next_map_choice();
    assert!(!map_choice_is_current(first), "the older choice is stale");
    assert!(map_choice_is_current(second));
}

#[test]
fn a_refused_load_leaves_the_job_view_as_it_was() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        setup_environment_map_callbacks(&ui, &ctx, &store);
        let (job, _) = job_from(lit_context("Sapphire", 0.3));
        begin(
            &ui,
            &mut RenderContext::lock(&ctx),
            7,
            0,
            Arc::new(job),
        );

        crate::gui::pickers::set_test_pick_answer(Some("C:/none.hdr".into()));
        ui.global::<ViewportModel>().invoke_env_map_choose();

        let view = loaded().expect("the job view shows");
        assert_eq!(view.id, 7);
        assert_eq!(view.hdr_request, 0);
        assert_eq!(view.hdr, HdrState::Studio);
        assert_eq!(
            ui.get_toast_message(),
            "The HDR map could not be loaded: the program is closing."
        );
    });
}

/// The one saved lighting of the scenarios below: a lighting of the cutter named "Dusk".
fn dusk(map: Option<&str>) -> LightingPreset {
    let mut preset = built_in_presets().remove(0);
    preset.flags = PresetFlags::USER;
    preset.name = "Dusk".to_owned();
    preset.exposure = 2.5;
    preset.env_map_path = map.map(str::to_owned);
    preset
}

/// The saved lightings wired over a job view of job 7; `preset` is the only saved lighting.
fn lighting_over_a_view(
    folder: &Path,
    preset: LightingPreset,
) -> (
    MainWindow,
    Arc<Mutex<RenderContext>>,
    Arc<SettingsPersister>,
    SharedString,
) {
    let ui = MainWindow::new().expect("the window is built");
    crate::gui::messages::install(&ui);
    let id = SharedString::from(preset.key().as_str());
    let file = SettingsFile {
        presets: vec![preset],
        ..SettingsFile::default()
    };
    let store = Arc::new(SettingsPersister::spawn(folder.join("settings.toml"), file));
    let ctx = Arc::new(Mutex::new(lit_context("Diamond", 0.3)));
    setup_lighting_preset_callbacks(
        &ui,
        &ctx,
        &store,
        &Arc::new(Mutex::new(1.0)),
        &SolidPreviewState::new(Arc::new(NullSink)),
    );
    begin(
        &ui,
        &mut ctx.lock().expect("the context"),
        7,
        3,
        Arc::new(job_with_map(None)),
    );
    (ui, ctx, store, id)
}

#[test]
fn a_refused_lighting_keeps_the_number_and_the_job_view() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store, id) =
            lighting_over_a_view(folder.path(), dusk(Some("no/such/map.hdr")));
        let asked = session::next_map_choice();

        ui.global::<ViewportModel>()
            .invoke_apply_lighting_preset(id);

        assert!(session::map_choice_is_current(asked));
        assert_eq!(session::active_job(), Some(7));
        assert_eq!(
            ctx.lock().expect("the context").exposure.to_bits(),
            1.337_f32.to_bits()
        );
        assert_eq!(
            store.snapshot().settings.exposure.to_bits(),
            SettingsFile::default().settings.exposure.to_bits()
        );
        assert_eq!(
            ui.get_toast_message(),
            "The lighting was not applied. The HDR map could not be loaded: the program is \
             closing."
        );
        assert_eq!(ui.get_toast_type(), "warning");
    });
}

#[test]
fn an_accepted_lighting_ends_the_job_view_and_is_the_newest_choice() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store, id) = lighting_over_a_view(folder.path(), dusk(None));
        let viewport = ui.global::<ViewportModel>();

        let asked = session::next_map_choice();
        viewport.invoke_apply_lighting_preset("preset:none".into());
        assert_eq!(session::active_job(), Some(7));
        assert!(session::map_choice_is_current(asked));
        assert_eq!(ui.get_toast_message(), "");

        viewport.invoke_apply_lighting_preset(id);
        assert_eq!(session::active_job(), None);
        assert!(!session::map_choice_is_current(asked));
        let (exposure, unmapped) = {
            let ctx = ctx.lock().expect("the context");
            (ctx.exposure, ctx.env_map.is_none())
        };
        assert_eq!(exposure.to_bits(), 2.5_f32.to_bits());
        assert!(unmapped);
        assert_eq!(
            store.snapshot().settings.exposure.to_bits(),
            2.5_f32.to_bits()
        );
        assert_eq!(ui.get_toast_message(), "Applied lighting 'Dusk'");
    });
}

pub(super) const ALL: [HdrState; 6] = [
    HdrState::Studio,
    HdrState::Pending,
    HdrState::Verified,
    HdrState::Unresolved,
    HdrState::Removed,
    HdrState::Replaced,
];

#[test]
fn a_landed_map_is_verified_or_unresolved_and_a_choice_replaces_or_falls_back() {
    assert_eq!(landed(true), HdrState::Verified);
    assert_eq!(landed(false), HdrState::Unresolved);
    assert_eq!(after_choice(true), HdrState::Replaced);
    assert_eq!(after_choice(false), HdrState::Removed);
    for state in ALL {
        let previous = if state == HdrState::Pending {
            HdrState::Unresolved
        } else {
            state
        };
        assert_eq!(choice_previous(state), previous);
        assert_eq!(choice_end(state, true), HdrState::Replaced);
        assert_eq!(choice_end(state, false), state);
    }
}

/// A still job lit by a map of its own, with the map and its file.
pub(super) fn mapped_job(name: &str) -> (RenderJobFile, Arc<EnvironmentMap>, PathBuf) {
    let path = write_hdr(name, 0.1);
    let (map, _) = load_hdr_file(&path).expect("the map loads");
    let mut ctx = lit_context("Sapphire", 0.3);
    ctx.set_env_map(Arc::clone(&map), &path.to_string_lossy());
    // A map is its own backdrop.
    ctx.switches.stone_shadow = false;
    ctx.tray_reflection = 0.0;
    let (job, _) = job_from(ctx);
    (job, map, path)
}

#[test]
fn a_map_lands_with_the_same_light_before_and_after_an_orbit() {
    let (job, map, path) = mapped_job("orbit");
    assert!(job.hdr.is_some());
    let look = look_from_job(&job, 7);
    let context = || {
        let mut ctx = lit_context("Diamond", 0.0);
        ctx.switches.stone_shadow = false;
        ctx.tray_reflection = 0.0;
        assert!(apply_to_context(&mut ctx, 7, &job, &look));
        apply_exact_light(&mut ctx, &look);
        ctx
    };
    let source = path.to_string_lossy();
    let mut map_first = context();
    map_first.set_env_map(Arc::clone(&map), &source);
    map_first.yaw += 0.7;
    let mut orbit_first = context();
    orbit_first.yaw += 0.7;
    orbit_first.set_env_map(Arc::clone(&map), &source);

    assert_eq!(
        map_first.effective_exposure().to_bits(),
        orbit_first.effective_exposure().to_bits()
    );
    assert_eq!(
        map_first.effective_backdrop().to_bits(),
        orbit_first.effective_backdrop().to_bits()
    );
    let capture = |ctx| {
        capture_update(
            &Mutex::new(ctx),
            &job,
            HdrState::Verified,
            EditViewMode::PathTraced,
            1024,
        )
        .expect("the view captures")
    };
    let one = capture(map_first);
    let other = capture(orbit_first);
    assert_eq!(one, other);
    assert_eq!(one.hdr, job.hdr);
    let _ = std::fs::remove_file(&path);
}

/// A small `.hdr` file named by `name` and `salt` in the temp folder.
fn write_hdr(name: &str, salt: f32) -> PathBuf {
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([(i as f32).mul_add(0.01, salt), 0.5, 0.25]))
        .collect();
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .expect("the map encodes");
    let path = std::env::temp_dir().join(format!(
        "pleochroma-cut-view-hdr-{name}-{}.hdr",
        std::process::id()
    ));
    std::fs::write(&path, &bytes).expect("the map is written");
    path
}

/// A still job of the default stone whose frozen map is `source`.
fn job_with_map(source: Option<HdrSource>) -> RenderJobFile {
    let (mut job, _) = job_from(lit_context("Diamond", 0.3));
    job.hdr = source;
    job
}

/// `capture_update` in every HDR state. Verified keeps the job's own frozen source when the
/// live map has the same hash and refuses a different one; Unresolved and Replaced take the live
/// source; Removed takes none when no map is live.
#[test]
fn an_update_takes_the_frozen_or_the_live_hdr_source_by_state() {
    let live_path = write_hdr("live", 0.1);
    let copy_path = write_hdr("copy", 0.1);
    std::fs::copy(&live_path, &copy_path).expect("the same bytes at a second place");
    let (map, asset) = load_hdr_file(&live_path).expect("the live map loads");
    let live_hash = hash_hex(asset.content_hash());
    let live_ctx = || {
        let mut ctx = lit_context("Diamond", 0.3);
        ctx.env_map = Some(map.clone());
        // A map is its own backdrop: the Stone Shadow and the Tray Reflection need the studio
        // rig with a backdrop and a scene that asks for either under a map is refused
        // (`SceneState::validate`).
        ctx.switches.stone_shadow = false;
        ctx.tray_reflection = 0.0;
        Mutex::new(ctx)
    };
    let same_bytes_elsewhere = HdrSource {
        path: copy_path.to_string_lossy().into_owned(),
        sha256_hex: live_hash.clone(),
    };

    let job = job_with_map(Some(same_bytes_elsewhere.clone()));
    let mode = EditViewMode::PathTraced;
    let verified = capture_update(&live_ctx(), &job, HdrState::Verified, mode, 1024)
        .expect("the live map has the frozen hash");
    assert_eq!(
        verified.hdr,
        Some(same_bytes_elsewhere),
        "Verified keeps job.hdr"
    );

    let other = job_with_map(Some(HdrSource {
        path: copy_path.to_string_lossy().into_owned(),
        sha256_hex: "0".repeat(64),
    }));
    let refused = capture_update(&live_ctx(), &other, HdrState::Verified, mode, 1024)
        .expect_err("a different live map is refused");
    assert!(refused.contains("no longer in this view"), "{refused}");

    for state in [HdrState::Unresolved, HdrState::Replaced] {
        let updated =
            capture_update(&live_ctx(), &other, state, mode, 1024).expect("the live source");
        let source = updated.hdr.expect("the live map is frozen");
        assert_eq!(
            Path::new(&source.path),
            asset.path(),
            "{state:?} takes the live path"
        );
        assert_eq!(
            source.sha256_hex, live_hash,
            "{state:?} takes the live hash"
        );
    }

    let bare = Mutex::new(lit_context("Diamond", 0.3));
    let removed =
        capture_update(&bare, &other, HdrState::Removed, mode, 1024).expect("no live map");
    assert_eq!(removed.hdr, None, "Removed with no live map freezes none");

    let _ = std::fs::remove_file(live_path);
    let _ = std::fs::remove_file(copy_path);
}
