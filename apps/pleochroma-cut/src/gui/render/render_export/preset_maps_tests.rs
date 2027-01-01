//! Tests of the fan-out's HDR maps and the pictures built from them.

use super::{
    map_files::MapFiles,
    preset_maps::{MapLane, MapResult, Residency, Step, decoded, fan_out_jobs, land, next_step},
    queue::{ExportJob, framed_distance},
    stone_measures::{StoneMeasures, Wanted},
    test_presets::{preset, usable},
};
use crate::{
    bridge::{
        export_thread::{SceneSnapshot, StoneLook},
        remote::hdr_asset::{asset_for, load_verified_hdr_file},
        render_thread::{RenderContext, load_env_map},
    },
    gui::{
        background::{Posted, Reply},
        render::{camera_lighting::orbit_distance_bounds, stone_pose::product_shot},
    },
    harness_support::refuse_next_thread,
    settings::{
        LightingPreset as SavedLightingPreset,
        model::{PresetFlags, built_in_presets},
    },
};
use glam::Vec3;
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_cut_test_support::app_source;
use pleochroma_net::messages::{content_hash, hash_hex};
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{Framing, FreeBand, planar_bounding_radius},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// What the export queue does with each picture, in order and without a window: it takes the
/// steps of [`next_step`] and [`land`] and computes nothing itself. `done` sees each picture
/// with its map in place (the stand-in for rendering it) and drops it. Returns the refusals
/// in order.
fn run_queue(
    mut jobs: VecDeque<ExportJob>,
    decode: &dyn Fn(&str) -> MapResult,
    mut done: impl FnMut(&ExportJob, &Residency),
) -> Vec<Option<String>> {
    let mut residency = Residency::default();
    let mut outcome = Vec::new();
    while let Some(step) = next_step(&mut jobs, &mut residency) {
        let job = match step {
            Step::Ready(job) => job,
            Step::Decode {
                mut job,
                path,
                needed_later,
            } => {
                land(&mut residency, &mut job, decode(&path), needed_later);
                job
            }
        };
        done(&job, &residency);
        outcome.push(job.refusal.clone());
    }
    outcome
}

fn base_scene() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext {
        env_map: Some(Arc::new(EnvironmentMap::uniform(2, 2, [0.5, 0.5, 0.5]))),
        ..Default::default()
    }))
    .expect("Diamond resolves")
}

fn map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
}

/// The next picture, which needs no decode.
fn ready(jobs: &mut VecDeque<ExportJob>, residency: &mut Residency) -> ExportJob {
    match next_step(jobs, residency) {
        Some(Step::Ready(job)) => job,
        Some(Step::Decode { path, .. }) => panic!("{path} is decoded"),
        None => panic!("no picture is left"),
    }
}

/// The next picture, whose map has to be decoded: the job, the path and `needed_later`.
fn to_decode(
    jobs: &mut VecDeque<ExportJob>,
    residency: &mut Residency,
) -> (ExportJob, String, bool) {
    match next_step(jobs, residency) {
        Some(Step::Decode {
            job,
            path,
            needed_later,
        }) => (job, path, needed_later),
        Some(Step::Ready(job)) => panic!("{} needs no decode", job.preset_label),
        None => panic!("no picture is left"),
    }
}

/// A 16 x 4 `.hdr` file at `path`; `salt` changes its texels.
fn write_hdr(path: &Path, salt: f32) {
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([(i as f32).mul_add(0.01, salt), 0.5, 0.25]))
        .collect();
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .expect("the map encodes");
    std::fs::write(path, &bytes).expect("the map is written");
}

/// The answer of `lane` for `path`, landed on this thread.
fn on_the_lane(lane: &MapLane, posted: &Posted, path: String) -> MapResult {
    let kept = Rc::new(RefCell::new(None));
    let answer = Rc::clone(&kept);
    let reply = Reply::expect_with(posted.poster(), move |lost_or_map| {
        *answer.borrow_mut() = Some(decoded(lost_or_map));
    });
    lane.submit(reply, path);
    posted.wait_for(1);
    posted.land();
    kept.take().expect("the decode is answered")
}

/// Every answer of the step function: what is held or needs no map is ready, everything else
/// is decoded, and a map stays only while a later picture names its file.
#[test]
fn the_queue_steps_decode_only_what_is_not_held() {
    let base = base_scene();
    let presets = [
        preset("A", Some("a.hdr"), usable()),
        preset("Plain", None, usable()),
        preset("A again", Some("a.hdr"), usable()),
        preset("B", Some("b.hdr"), usable()),
    ];
    for third_refused in [false, true] {
        let mut jobs = fan_out_jobs(
            &base,
            &presets,
            1.5,
            1.0,
            &MapFiles::default(),
            &StoneMeasures::default(),
        );
        if third_refused {
            jobs[3].refusal = Some("gone".into());
            jobs[3].pending_map = None;
        }
        let mut residency = Residency::default();
        assert_eq!(ready(&mut jobs, &mut residency).preset_label, "");

        let (mut a, path, needed_later) = to_decode(&mut jobs, &mut residency);
        assert_eq!((path.as_str(), needed_later), ("a.hdr", !third_refused));
        let held = map();
        land(&mut residency, &mut a, Ok(Arc::clone(&held)), needed_later);

        let plain = ready(&mut jobs, &mut residency);
        assert!(plain.scene.env_map.is_none());

        let again = ready(&mut jobs, &mut residency);
        if third_refused {
            assert_eq!(again.refusal.as_deref(), Some("gone"));
        } else {
            let map = again.scene.env_map.as_ref().expect("the held map");
            assert!(Arc::ptr_eq(map, &held));
        }
        assert!(residency.key().is_none());

        let (_, path, needed_later) = to_decode(&mut jobs, &mut residency);
        assert_eq!((path.as_str(), needed_later), ("b.hdr", false));
        assert!(next_step(&mut jobs, &mut residency).is_none());
    }
}

/// The lane answers with the map, with the loader's own text, and with a sentence when its
/// thread is refused; the next request starts it.
#[test]
fn a_map_is_decoded_on_a_lane_of_its_own() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sky.hdr");
    write_hdr(&file, 0.2);
    let path = file.to_string_lossy().into_owned();
    let posted = Posted::default();
    let lane = MapLane::default();

    let fault = refuse_next_thread("export-maps");
    let refused = on_the_lane(&lane, &posted, path.clone()).expect_err("refused");
    assert!(fault.reached());
    assert!(
        refused.starts_with("The HDR map could not be loaded: "),
        "{refused}"
    );

    let map = on_the_lane(&lane, &posted, path).expect("the next try");
    assert_eq!((map.width(), map.height()), (16, 4));

    let missing = dir
        .path()
        .join("missing.hdr")
        .to_string_lossy()
        .into_owned();
    let expected = load_env_map(&missing).err();
    assert!(expected.is_some());
    assert_eq!(on_the_lane(&lane, &posted, missing).err(), expected);
}

/// The shared HDR worker has two waiting places that a click can fill, so no picture of an
/// export or of Add to Queue waits there.
#[test]
fn no_picture_waits_in_the_queue_of_the_lighting_tab() {
    let mut files = app_source::sources("src/gui/render/render_export", "rs");
    files.push(app_source::source("src/gui/render_jobs/capture_still.rs"));
    // Put together so this test does not find itself.
    let shared = [
        ["decode", "_then"].concat(),
        ["queue_hdr", "_work"].concat(),
        ["ready", "_job"].concat(),
    ];
    for file in &files {
        let code = file.code();
        for name in &shared {
            assert!(!code.contains(name.as_str()), "{}: {name}", file.path());
        }
    }
}

/// A lighting that names the file of the map on screen, in another spelling, gets that very
/// map.
#[test]
fn a_lighting_with_the_map_on_screen_gets_that_map() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sky.hdr");
    write_hdr(&file, 0.2);
    let on_screen = load_env_map(&file.to_string_lossy()).expect("the map loads");
    let id = on_screen.id();
    let (job, residency) = lighting_of(&dir.path().join(".").join("sky.hdr"), || {});
    let shown = job.scene.env_map.as_ref().expect("the picture has a map");
    assert!(Arc::ptr_eq(shown, &on_screen));
    assert_eq!(shown.id(), id);
    assert!(residency.key().is_none());
}

/// An edited file is another map, and a queued job of the picture loads it by its hash.
#[test]
fn an_edited_file_is_exported_as_it_is_now() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sky.hdr");
    write_hdr(&file, 0.2);
    let on_screen = load_env_map(&file.to_string_lossy()).expect("the map loads");
    let (job, _) = lighting_of(&file, || write_hdr(&file, 0.9));
    let shown = job.scene.env_map.as_ref().expect("the picture has a map");
    assert!(!Arc::ptr_eq(shown, &on_screen));
    let hash = *asset_for(shown).expect("a loaded map").content_hash();
    assert_eq!(hash, content_hash(&std::fs::read(&file).expect("reads")));
    let verified = load_verified_hdr_file(&file, Some(&hash_hex(&hash)));
    assert!(verified.is_ok());
}

/// The picture of one lighting whose map is `path`, made ready the way the queue does it,
/// and the residency afterwards. `before_the_step` runs after the fan-out.
fn lighting_of(path: &Path, before_the_step: impl FnOnce()) -> (ExportJob, Residency) {
    let text = path.to_string_lossy().into_owned();
    let files = MapFiles::look(&std::iter::once(text.clone()).collect());
    let presets = [preset("Sky", Some(&text), usable())];
    let mut jobs = fan_out_jobs(
        &base_scene(),
        &presets,
        1.5,
        1.0,
        &files,
        &StoneMeasures::default(),
    );
    before_the_step();
    let mut residency = Residency::default();
    ready(&mut jobs, &mut residency);
    let (mut job, path, needed_later) = to_decode(&mut jobs, &mut residency);
    let result = on_the_lane(&MapLane::default(), &Posted::default(), path);
    land(&mut residency, &mut job, result, needed_later);
    (job, residency)
}

/// The residency keeps a map between two pictures that use it and no longer.
#[test]
fn the_map_of_an_export_lives_as_long_as_somebody_uses_it() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    let presets = [
        preset("One", Some("sky"), usable()),
        preset("None", None, usable()),
        preset("Two", Some("sky"), usable()),
        preset("Last", Some("last"), usable()),
    ];
    let jobs = fan_out_jobs(
        &base,
        &presets,
        1.5,
        1.0,
        &MapFiles::default(),
        &StoneMeasures::default(),
    );
    let first: RefCell<Option<std::sync::Weak<EnvironmentMap>>> = RefCell::new(None);
    let decodes: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let decode = |path: &str| -> MapResult {
        let map = map();
        decodes.borrow_mut().push(path.to_owned());
        first
            .borrow_mut()
            .get_or_insert_with(|| Arc::downgrade(&map));
        Ok(map)
    };
    let mut alive = Vec::new();
    run_queue(jobs, &decode, |job, _| {
        if !job.preset_label.is_empty() {
            let held = first
                .borrow()
                .as_ref()
                .is_some_and(|weak| weak.upgrade().is_some());
            alive.push((job.preset_label.clone(), held));
        }
    });
    let expected = [
        ("One", true),
        ("None", true),
        ("Two", true),
        ("Last", false),
    ]
    .map(|(label, held)| (label.to_owned(), held));
    assert_eq!(alive, expected);
    assert_eq!(*decodes.borrow(), ["sky", "last"]);
}

/// A preset whose HDR map file is missing is refused under its own name
/// with the reason, before anything is decoded, and the base capture's map never lights it: with
/// that map the picture would be rendered in another environment.
#[test]
fn a_preset_whose_map_file_is_missing_is_refused_before_any_decode() {
    let base = base_scene();
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir
        .path()
        .join("missing.hdr")
        .to_string_lossy()
        .into_owned();
    let folder = dir.path().to_string_lossy().into_owned();
    let file = dir.path().join("sky.hdr");
    std::fs::write(&file, b"x").expect("writes");
    let good = file.to_string_lossy().into_owned();
    let paths: BTreeSet<String> = [&missing, &folder, &good].into_iter().cloned().collect();
    let files = MapFiles::look(&paths);
    let presets = [
        preset("Broken", Some(&missing), usable()),
        preset("Folder", Some(&folder), usable()),
        preset("Good", Some(&good), usable()),
    ];
    let jobs = fan_out_jobs(&base, &presets, 1.5, 1.0, &files, &StoneMeasures::default());
    assert_eq!(jobs.len(), 4, "the base picture and one per preset");
    assert!(jobs[0].refusal.is_none(), "the current view still renders");
    let line = jobs[1].refusal_line().expect("Broken is refused");
    assert!(line.starts_with("Broken: its HDR map "), "{line}");
    assert!(
        line.contains(&missing) && line.contains(" could not be loaded: "),
        "{line}"
    );
    let line = jobs[2].refusal_line().expect("Folder is refused");
    assert!(line.ends_with("it is not a file"), "{line}");
    assert!(jobs[1].pending_map.is_none() && jobs[2].pending_map.is_none());
    assert!(jobs[3].refusal.is_none() && jobs[3].pending_map.is_some());
}

/// The fan-out decodes nothing. A picture lays itself out for its map (turn, exposure)
/// and keeps the map as a reference, with the base capture's map taken away; a preset with no
/// map carries none.
#[test]
fn the_fan_out_keeps_maps_as_references_and_decodes_nothing() {
    let base = base_scene();
    let mut a = preset("A", Some("sky.hdr"), usable());
    a.env_map_yaw_deg = 90.0;
    let studio = preset("Studio", None, usable());
    let jobs = fan_out_jobs(
        &base,
        &[a, studio],
        1.5,
        1.0,
        &MapFiles::default(),
        &StoneMeasures::default(),
    );
    assert!(jobs.iter().all(|job| job.refusal.is_none()));
    assert!(
        jobs[1].scene.env_map.is_none(),
        "not the base capture's map, not yet its own"
    );
    assert_eq!(
        jobs[1].pending_map.as_ref().map(|p| p.path.as_str()),
        Some("sky.hdr")
    );
    assert!((jobs[1].scene.hdr_orientation.yaw - 90.0_f32.to_radians()).abs() < 1e-6);
    assert!(
        (jobs[1].scene.exposure - 0.8).abs() < 1e-6,
        "an HDR map keeps the plain exposure"
    );
    assert!(jobs[2].pending_map.is_none() && jobs[2].scene.env_map.is_none());
}

/// The maps are decoded one at a time as the pictures come up. Presets naming different
/// files in sequence never have two decoded maps alive at once (the first is released when the
/// next is decoded), and presets naming one file share one decode while a later picture needs
/// it, which is then released after the last one.
#[test]
fn at_most_one_decoded_map_is_resident_across_a_sequence() {
    let base = base_scene();
    let presets = [
        preset("A", Some("a.hdr"), usable()),
        preset("A again", Some("a.hdr"), usable()),
        preset("B", Some("b.hdr"), usable()),
        preset("C", Some("c.hdr"), usable()),
    ];
    let jobs = fan_out_jobs(
        &base,
        &presets,
        1.5,
        1.0,
        &MapFiles::default(),
        &StoneMeasures::default(),
    );
    let made: std::cell::RefCell<Vec<(String, std::sync::Weak<EnvironmentMap>)>> =
        std::cell::RefCell::new(Vec::new());
    let decode = |path: &str| -> MapResult {
        let map = map();
        made.borrow_mut()
            .push((path.to_owned(), Arc::downgrade(&map)));
        Ok(map)
    };
    let mut seen = 0;
    let refusals = run_queue(jobs, &decode, |job, residency| {
        seen += 1;
        if job.preset_label.is_empty() {
            return;
        }
        // Alive now: this picture's map, plus the resident one when a later picture needs it.
        let alive = made
            .borrow()
            .iter()
            .filter(|(_, weak)| weak.upgrade().is_some())
            .count();
        assert!(alive <= 1, "{} alive at {}", alive, job.preset_label);
        if job.preset_label == "C" {
            assert!(
                residency.key().is_none(),
                "released after the last picture needing it"
            );
        }
    });
    assert_eq!(seen, 5);
    assert!(refusals.iter().all(Option::is_none));
    let decodes: Vec<String> = made.borrow().iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(
        decodes,
        ["a.hdr", "b.hdr", "c.hdr"],
        "a.hdr decoded once for both pictures"
    );
}

/// A map that fails refuses only its own picture, under its own name; the pictures before
/// and after it render with their own maps, and the failure is not replaced by another map.
#[test]
fn a_failed_map_refuses_only_its_job() {
    let base = base_scene();
    let presets = [
        preset("Good", Some("good.hdr"), usable()),
        preset("Bad", Some("bad.hdr"), usable()),
        preset("Fine", Some("good.hdr"), usable()),
    ];
    let jobs = fan_out_jobs(
        &base,
        &presets,
        1.5,
        1.0,
        &MapFiles::default(),
        &StoneMeasures::default(),
    );
    let decode = |path: &str| -> MapResult {
        if path == "bad.hdr" {
            Err("not a Radiance file".to_string())
        } else {
            Ok(map())
        }
    };
    let mut with_map = Vec::new();
    let refusals = run_queue(jobs, &decode, |job, _| {
        with_map.push(job.scene.env_map.is_some());
    });
    assert!(refusals[0].is_none() && refusals[1].is_none());
    let bad = refusals[2].as_deref().expect("Bad is refused");
    assert!(
        bad.contains("bad.hdr") && bad.contains("not a Radiance file"),
        "{bad}"
    );
    assert!(
        refusals[3].is_none(),
        "the queue goes on with the next picture"
    );
    // The current view keeps the base capture's own map; Bad gets none, not that one.
    assert_eq!(with_map, [true, true, false, true]);
}

/// Two spellings of one file are one map: the key is the canonical path, and falls back
/// to the given path when the file cannot be canonicalized.
#[test]
fn two_spellings_of_one_file_share_one_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sky.hdr");
    std::fs::write(&file, b"x").expect("writes");
    let plain = file.to_string_lossy().into_owned();
    let dotted = dir
        .path()
        .join(".")
        .join("sky.hdr")
        .to_string_lossy()
        .into_owned();
    assert_ne!(plain, dotted);
    let paths: BTreeSet<String> = [&plain, &dotted].into_iter().cloned().collect();
    let files = MapFiles::look(&paths);
    let base = base_scene();
    let jobs = fan_out_jobs(
        &base,
        &[
            preset("A", Some(&plain), usable()),
            preset("B", Some(&dotted), usable()),
        ],
        1.5,
        1.0,
        &files,
        &StoneMeasures::default(),
    );
    assert_eq!(jobs[1].map_key(), jobs[2].map_key());
    let decodes = Cell::new(0_u32);
    run_queue(
        jobs,
        &|_| {
            decodes.set(decodes.get() + 1);
            Ok(map())
        },
        |_, _| {},
    );
    assert_eq!(decodes.get(), 1, "one decode for both spellings");
}

/// The Grading tray is framed to the stone in the export's own picture, as the live
/// apply frames it (Fit), not at the distance stored for one stone; a view the cutter saved
/// keeps its own distance.
#[test]
fn a_built_in_view_is_framed_to_the_stone_for_the_pictures_aspect() {
    let base = base_scene();
    let camera = |mut p: SavedLightingPreset| {
        p.camera_yaw = Some(0.3);
        p.camera_pitch = Some(0.4);
        p.camera_roll = Some(0.0);
        p
    };
    let tray = camera(preset(
        "Tray",
        None,
        PresetFlags {
            built_in: true,
            ..usable()
        },
    ));
    let saved = camera(preset("Mine", None, usable()));
    let radius = planar_bounding_radius(&StoneGeometryBuf {
        planes: base.active_planes.clone(),
        ..StoneGeometryBuf::default()
    })
    .expect("the stone closes");
    let files = MapFiles::default();
    let measures = StoneMeasures::of(
        &base.active_planes,
        &base.tools,
        Wanted {
            corners: true,
            radius: true,
            look: true,
        },
    );
    let wide = fan_out_jobs(&base, &[tray.clone(), saved], 1.5, 1.0, &files, &measures);
    let tall = fan_out_jobs(&base, &[tray], 1.5, 0.5, &files, &measures);
    let fitted = Framing::of(radius, FreeBand::new(1.0, 1.0, 0.0, 0.0)).distance;
    assert!(
        (wide[1].scene.distance - fitted).abs() < 1e-5,
        "the tray is fitted"
    );
    assert!(
        tall[1].scene.distance > wide[1].scene.distance,
        "a taller picture needs the stone further away"
    );
    assert!(
        (wide[2].scene.distance - fitted).abs() > 1e-3,
        "a view the cutter saved keeps its own distance"
    );
    // The export frames with the one shared rule.
    let framed = |aspect| framed_distance(measures.radius, aspect).expect("a measured stone");
    assert_eq!(wide[1].scene.distance.to_bits(), framed(1.0).to_bits());
    assert_eq!(tall[1].scene.distance.to_bits(), framed(0.5).to_bits());
}

/// The fan-out measures nothing itself: it lays the pictures out with the numbers handed in.
#[test]
fn the_pictures_are_laid_out_with_the_numbers_they_are_given() {
    let base = base_scene();
    // The look at a stone that does not close, handed in for one that does.
    let measures = StoneMeasures {
        corners: vec![
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::NEG_Z,
            0.5 * Vec3::Y,
            -0.5 * Vec3::Y,
        ],
        radius: Some(3.0),
        look: Some(StoneLook::at(&[], &[])),
    };
    let built_in = |name: &str| {
        built_in_presets()
            .into_iter()
            .find(|preset| preset.name == name)
            .expect("the built-in exists")
    };
    let tray = built_in("Grading tray");
    let presets = [
        tray.clone(),
        built_in("Presentation"),
        preset("Mood", None, usable()),
    ];
    let files = MapFiles::default();

    let jobs = fan_out_jobs(&base, &presets, 1.5, 1.0, &files, &measures);
    let fitted = Framing::of(3.0, FreeBand::new(1.0, 1.0, 0.0, 0.0)).distance;
    assert!((jobs[1].scene.distance - fitted).abs() < 1e-5);
    let shot = product_shot(
        &measures.corners,
        base.yaw,
        base.stone_pose.spin_deg,
        1.0,
    )
    .expect("the corners bound a stone");
    let laid = &jobs[2].scene;
    assert_eq!(laid.stone_pose, shot.pose);
    assert_eq!(laid.yaw.to_bits(), shot.yaw.to_bits());
    assert_eq!(laid.pitch.to_bits(), shot.pitch.to_bits());
    assert_eq!(laid.camera_roll.to_bits(), shot.roll.to_bits());
    assert_eq!(laid.distance.to_bits(), shot.distance.to_bits());
    assert_eq!(laid.camera_pan, shot.pan);
    assert!(laid.tray.stone_shadow());
    assert!(!laid.tray.stone_closed(), "only the handed look says so");
    let mood = &jobs[3].scene;
    assert!(mood.tray.stone_closed());
    assert_eq!(mood.yaw.to_bits(), base.yaw.to_bits());
    assert_eq!(mood.pitch.to_bits(), base.pitch.to_bits());
    assert_eq!(mood.distance.to_bits(), base.distance.to_bits());
    assert_eq!(mood.camera_pan, base.camera_pan);

    let unmeasured = fan_out_jobs(&base, &presets, 1.5, 1.0, &files, &StoneMeasures::default());
    let (nearest, furthest) = orbit_distance_bounds(1.5);
    let saved = tray
        .values()
        .sanitised()
        .camera_distance
        .expect("the tray has a distance")
        .clamp(nearest, furthest);
    assert_eq!(unmeasured[1].scene.distance.to_bits(), saved.to_bits());
    assert_eq!(unmeasured[2].scene.stone_pose, base.stone_pose);
    assert_eq!(unmeasured[2].scene.pitch.to_bits(), base.pitch.to_bits());
    assert!(unmeasured[2].scene.tray.stone_closed(), "from its own look");
}

/// The saved lighting of these tests is written in one place.
#[test]
fn the_full_lighting_stands_once_in_the_tests() {
    // Put together so this test does not find itself.
    let literal = ["env_map_yaw_deg: ", "0.0,"].concat();
    let forwarder = ["fn over", "lay("].concat();
    let files = app_source::sources("src/gui/render/render_export", "rs");
    let (mut literals, mut forwarders) = (0, 0);
    for file in &files {
        let code = file.code();
        literals += code.matches(literal.as_str()).count();
        forwarders += code.matches(forwarder.as_str()).count();
    }
    assert_eq!((literals, forwarders), (1, 0));
    let queue_tests = app_source::source("src/gui/render/render_export/queue/tests.rs");
    let temp_dir = ["temp", "_dir()"].concat();
    assert!(!queue_tests.code().contains(temp_dir.as_str()));
}
