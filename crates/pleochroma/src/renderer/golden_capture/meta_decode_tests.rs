//! The structured decode of `meta.json` and the comparison of bare
//! files through their own manifests.

use std::path::{Path, PathBuf};

use glam::Vec3;

use super::{
    compare::{Verdict, write_f32_buffer},
    compare_dirs::{CompareDirsError, compare_directories, compare_listed_files},
    meta::{CaptureMeta, parse_meta, read_meta},
};

/// One scene entry: `(name, file, width, height, spp)`; `spp` `None` leaves the key out.
type Entry<'a> = (&'a str, &'a str, u32, u32, Option<u32>);

fn scene_json((name, file, width, height, spp): &Entry<'_>) -> String {
    let spp = spp.map_or_else(String::new, |spp| format!("\"spp\": {spp}, "));
    format!(
        "{{ \"name\": \"{name}\", \"file\": \"{file}\", \"width\": {width}, \"height\": {height}, \
         {spp}\"max_bounces\": 8, \"sample_offset\": 0, \"material\": \"Spinel\" }}"
    )
}

fn meta_text(entries: &[Entry<'_>]) -> String {
    let scenes: Vec<String> = entries.iter().map(scene_json).collect();
    format!(
        "{{ \"adapter\": {{ \"name\": \"GPU \\\"one\\\"\", \"vendor\": 1, \"device\": 2, \
         \"backend\": \"Vulkan\", \"driver\": \"d\", \"driver_info\": \"i\" }}, \
         \"pipeline\": \"megakernel\", \"shader_src_fnv1a64\": \"0x1\", \"scenes\": [{}] }}",
        scenes.join(", ")
    )
}

/// A fresh capture directory with a `meta.json` and one buffer per `(file, pixels, value)`.
fn capture(case: &str, side: &str, entries: &[Entry<'_>], files: &[(&str, usize, f32)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pleochroma_meta_decode_{case}_{side}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("capture directory");
    std::fs::write(dir.join("meta.json"), meta_text(entries)).expect("meta.json");
    for (file, pixels, value) in files {
        write_f32_buffer(&dir.join(file), &vec![Vec3::splat(*value); *pixels]).expect("buffer");
    }
    dir
}

fn listed(dir: &Path) -> CaptureMeta {
    read_meta(dir).expect("the capture's meta.json decodes")
}

/// Required fields, unique scene names and files, malformed JSON and an unknown version are each
/// refused; escaped names read back, and a scene without `spp` does not pair with its
/// neighbour's.
#[test]
fn the_decode_refuses_what_a_key_search_accepted() {
    let one: Entry<'_> = ("a", "a.f32", 2, 2, Some(4));
    let ok = parse_meta(&meta_text(&[one])).expect("a complete document decodes");
    assert!(
        ok.adapter
            .starts_with("GPU \"one\" vendor=1 device=2 backend=Vulkan")
    );
    assert_eq!(ok.scenes[0].file, "a.f32");

    let missing_first_spp = meta_text(&[("a", "a.f32", 2, 2, None), ("b", "b.f32", 2, 2, Some(4))]);
    assert!(
        parse_meta(&missing_first_spp).is_err(),
        "the first scene lacks spp"
    );
    let duplicate_name = meta_text(&[one, ("a", "b.f32", 2, 2, Some(4))]);
    assert!(
        parse_meta(&duplicate_name).is_err(),
        "a scene name appears twice"
    );
    let duplicate_file = meta_text(&[one, ("b", "a.f32", 2, 2, Some(4))]);
    assert!(parse_meta(&duplicate_file).is_err(), "a file appears twice");
    for file in ["../a.f32", "dir/a.f32", "a.txt", ".f32"] {
        let path = meta_text(&[("a", file, 2, 2, Some(4))]);
        assert!(
            parse_meta(&path).is_err(),
            "the scene file {file} is not a plain .f32 name"
        );
    }
    let duplicate_key =
        meta_text(&[one]).replace("\"pipeline\"", "\"pipeline\": \"x\", \"pipeline\"");
    assert!(parse_meta(&duplicate_key).is_err(), "a key appears twice");
    let version = meta_text(&[one]).replace("{ \"adapter\"", "{ \"meta_version\": 2, \"adapter\"");
    assert!(parse_meta(&version).is_err(), "an unknown meta_version");
    assert!(parse_meta("{ \"adapter\": ").is_err(), "truncated JSON");
    assert!(parse_meta(&meta_text(&[])).is_err(), "an empty scene list");
}

/// Two bare files compare through their own manifests with the scene's own size: non-default
/// dimensions compare as listed, an unlisted identical file, swapped files of different scenes
/// and a truncated buffer are each refused.
#[test]
fn bare_files_compare_through_their_own_manifests_only() {
    let wide: Entry<'_> = ("wide", "wide.f32", 3, 2, Some(4));
    let tall: Entry<'_> = ("tall", "tall.f32", 2, 3, Some(4));
    let both = [wide, tall];
    let files = [
        ("wide.f32", 6, 1.0),
        ("tall.f32", 6, 2.0),
        ("stray.f32", 6, 1.0),
    ];
    let (a, b) = (
        capture("bare", "a", &both, &files),
        capture("bare", "b", &both, &files),
    );
    let (meta_a, meta_b) = (listed(&a), listed(&b));

    let exact = compare_listed_files(
        (&a.join("wide.f32"), &meta_a),
        (&b.join("wide.f32"), &meta_b),
    )
    .expect("the listed scene compares with its own 3 x 2 size");
    assert_eq!(exact.verdict, Verdict::Exact);
    assert_eq!(exact.scene_name, "wide");

    let unlisted = compare_listed_files(
        (&a.join("stray.f32"), &meta_a),
        (&b.join("stray.f32"), &meta_b),
    );
    assert!(
        matches!(unlisted, Err(CompareDirsError::NotListed { .. })),
        "{unlisted:?}"
    );

    let swapped = compare_listed_files(
        (&a.join("wide.f32"), &meta_a),
        (&b.join("tall.f32"), &meta_b),
    );
    assert!(
        matches!(swapped, Err(CompareDirsError::DifferentScenes { .. })),
        "{swapped:?}"
    );

    let short = capture(
        "bare",
        "c",
        &both,
        &[("wide.f32", 5, 1.0), ("tall.f32", 6, 2.0)],
    );
    let truncated = compare_listed_files(
        (&a.join("wide.f32"), &meta_a),
        (&short.join("wide.f32"), &listed(&short)),
    );
    assert!(
        matches!(truncated, Err(CompareDirsError::Unreadable { .. })),
        "{truncated:?}"
    );
    for dir in [a, b, short] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Stored-format rule: a version-0 manifest as the old writer produced it (no `meta_version`, no
/// scene `file`) still loads, each scene's file being `<name>.f32`, and its directories compare.
#[test]
fn a_version_0_manifest_without_file_keys_still_compares() {
    let entry: Entry<'_> = ("old_scene", "old_scene.f32", 2, 2, Some(4));
    let files = [("old_scene.f32", 4, 1.0)];
    let (a, b) = (
        capture("v0", "a", &[entry], &files),
        capture("v0", "b", &[entry], &files),
    );
    let legacy = meta_text(&[entry]).replace("\"file\": \"old_scene.f32\", ", "");
    assert!(!legacy.contains("\"file\"") && !legacy.contains("meta_version"));
    for dir in [&a, &b] {
        std::fs::write(dir.join("meta.json"), &legacy).expect("the old manifest");
    }
    let meta = listed(&a);
    assert_eq!(meta.scenes[0].file, "old_scene.f32");
    let results = compare_directories(&a, &b, &meta)
        .expect("the old capture compares")
        .results;
    let bare = compare_listed_files(
        (&a.join("old_scene.f32"), &meta),
        (&b.join("old_scene.f32"), &listed(&b)),
    );
    let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    assert_eq!(results[0].verdict, Verdict::Exact);
    assert_eq!(
        bare.expect("bare files of an old capture compare").verdict,
        Verdict::Exact
    );
}

/// A version-0 manifest whose scene NAME is a path (`../a`) is refused,
/// because the file derived from it (`../a.f32`) is not a plain name; a manifest of version 1
/// that lacks the scene `file` is refused, because only version 0 may derive it.
#[test]
fn a_path_like_legacy_scene_name_and_a_version_1_manifest_without_file_are_refused() {
    let legacy_path =
        meta_text(&[("../a", "x.f32", 2, 2, Some(4))]).replace("\"file\": \"x.f32\", ", "");
    assert!(!legacy_path.contains("\"file\"") && !legacy_path.contains("meta_version"));
    assert!(
        parse_meta(&legacy_path).is_err(),
        "the derived file ../a.f32 is not a plain name"
    );

    let plain = meta_text(&[("a", "a.f32", 2, 2, Some(4))]);
    let without_file = plain
        .replace("\"file\": \"a.f32\", ", "")
        .replace("{ \"adapter\"", "{ \"meta_version\": 1, \"adapter\"");
    assert!(without_file.contains("\"meta_version\": 1") && !without_file.contains("\"file\""));
    assert!(
        parse_meta(&without_file).is_err(),
        "version 1 requires the scene file"
    );
}

/// The directory comparison reads each scene from the file the manifest lists, so a scene whose
/// file name differs from its scene name compares.
#[test]
fn directories_compare_the_files_the_manifest_lists() {
    let entry: Entry<'_> = ("scene", "other_name.f32", 2, 2, Some(4));
    let files = [("other_name.f32", 4, 1.0)];
    let (a, b) = (
        capture("dirs", "a", &[entry], &files),
        capture("dirs", "b", &[entry], &files),
    );
    let results = compare_directories(&a, &b, &listed(&a))
        .expect("the listed file compares")
        .results;
    let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].verdict, Verdict::Exact);
}
