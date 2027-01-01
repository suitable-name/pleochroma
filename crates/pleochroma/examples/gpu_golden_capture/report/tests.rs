//! The report and exit status of `compare` over small captures.

use std::path::{Path, PathBuf};

use glam::Vec3;

use super::run_compare;
use crate::{
    compare::write_f32_buffer,
    meta::Waivers,
    meta_json,
    renderers::{Observed, Submission},
    scenes::{SceneBundle, all_scenes},
};

fn three_scenes() -> Vec<SceneBundle> {
    all_scenes().into_iter().take(3).collect()
}

/// A capture directory: the production `meta.json` of `scenes` and a buffer for each of them.
fn capture(case: &str, side: &str, scenes: &[SceneBundle]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gpu_golden_capture_report_{case}_{side}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the temp directory can be created");
    let submitted: Vec<Submission> = scenes
        .iter()
        .map(|scene| Submission {
            scene: scene.name.to_owned(),
            paths: vec!["megakernel"],
        })
        .collect();
    let observed = Observed {
        pipeline: "megakernel",
        stage_ends: "",
        adapter: "x",
        submitted: &submitted,
    };
    let info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
    let text = meta_json(&info, "2026-12-22", 1, &observed, scenes).expect("publishable");
    std::fs::write(dir.join("meta.json"), text).expect("meta.json is written");
    for scene in scenes {
        write_buffer(&dir, scene, 1.0);
    }
    dir
}

/// The buffer file of `scene`, its first value `first`.
fn write_buffer(dir: &Path, scene: &SceneBundle, first: f32) {
    let pixels = (scene.width * scene.height) as usize;
    let mut buffer = vec![Vec3::ONE; pixels];
    buffer[0].x = first;
    write_f32_buffer(&dir.join(format!("{}.f32", scene.name)), &buffer).expect("a buffer file");
}

/// The exit status, standard output and standard error of `compare a b`; removes both.
fn compare(a: &Path, b: &Path) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_compare(a, b, Waivers::default(), &mut out, &mut err)
        .expect("writing to a buffer succeeds");
    let _ = (std::fs::remove_dir_all(a), std::fs::remove_dir_all(b));
    (
        code,
        String::from_utf8(out).expect("UTF-8 output"),
        String::from_utf8(err).expect("UTF-8 errors"),
    )
}

fn pair(case: &str) -> (PathBuf, PathBuf, Vec<SceneBundle>) {
    let scenes = three_scenes();
    (
        capture(case, "a", &scenes),
        capture(case, "b", &scenes),
        scenes,
    )
}

/// Two equal captures count three listed and compared scenes and exit 0.
#[test]
fn equal_captures_report_every_listed_scene_as_compared() {
    let (a, b, _) = pair("equal");
    let (code, out, err) = compare(&a, &b);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("3 scenes listed, 3 compared, 0 missing, 0 failed, 0 to review"),
        "{out}"
    );
    assert!(out.contains("3 of 3 scenes compared, all PASSED"), "{out}");
    assert_eq!(err, "");
}

/// A missing scene is named with its capture, counted once even when both
/// captures lack it, and fails the run; the other scenes are still compared. Fails when the
/// report lists only the compared rows or stops before its totals.
#[test]
fn a_missing_scene_is_listed_counted_and_fails_the_run() {
    for (case, in_a, in_b) in [("in_b", false, true), ("in_both", true, true)] {
        let (a, b, scenes) = pair(case);
        let file = format!("{}.f32", scenes[1].name);
        for (dir, remove) in [(&a, in_a), (&b, in_b)] {
            if remove {
                std::fs::remove_file(dir.join(&file)).expect("the file is removed");
            }
        }
        let (code, out, err) = compare(&a, &b);
        assert_eq!(code, 1, "{case}: {out}{err}");
        assert!(
            out.contains("3 scenes listed, 2 compared, 1 missing, 0 failed, 0 to review"),
            "{case}: {out}"
        );
        assert!(!out.contains("all PASSED"), "{case}: {out}");
        for (capture, removed) in [("<a>", in_a), ("<b>", in_b)] {
            let line = format!("scene {}: missing file in {capture}:", scenes[1].name);
            assert_eq!(err.contains(&line), removed, "{case}: {err}");
        }
    }
}

/// A scene whose buffer holds a NaN is the one failed scene of three.
#[test]
fn a_failed_scene_is_counted_and_named() {
    let (a, b, scenes) = pair("failed");
    write_buffer(&b, &scenes[2], f32::NAN);
    let (code, out, _) = compare(&a, &b);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("3 scenes listed, 3 compared, 0 missing, 1 failed, 0 to review"),
        "{out}"
    );
    assert!(out.contains(&format!("FAIL: {}", scenes[2].name)), "{out}");
}

/// A scene whose metadata differs is refused with the scene, the field and
/// both values, and nothing counts as compared. Fails when the mismatch line drops any of them.
#[test]
fn a_metadata_difference_names_the_scene_the_field_and_both_values() {
    let scenes = three_scenes();
    let mut changed = three_scenes();
    changed[1].spp = 128;
    let a = capture("meta", "a", &scenes);
    let b = capture("meta", "b", &changed);
    let (code, out, err) = compare(&a, &b);
    assert_eq!(code, 2, "{out}{err}");
    let line = format!("scene {}: spp a=64 b=128", scenes[1].name);
    assert!(err.contains(&line), "{err}");
    assert!(!err.contains(scenes[0].name), "{err}");
    assert!(out.contains("3 scenes listed, 0 compared"), "{out}");
}
