//! A picture's line and file name say what lights it, so no rig word goes into one without a
//! look for the HDR map.

use pleochroma_cut_test_support::app_source::production_sources;

/// The folders whose code words a job's line or names a picture's file.
const FOLDERS: [&str; 3] = [
    "src/gui/render_jobs/",
    "src/gui/render/render_export/",
    "src/gui/tilt/video_export/",
];

/// Whether `before` ends inside the arguments of a `lighting_name(` call.
fn inside_call(before: &str) -> bool {
    before.rfind("lighting_name(").is_some_and(|at| {
        let depth = before[at..].chars().fold(0_i32, |depth, c| match c {
            '(' => depth + 1,
            ')' => depth - 1,
            _ => depth,
        });
        depth > 0
    })
}

/// The number of rig words of `code` that are not handed to `lighting_name`.
fn bare_rig_words(code: &str) -> usize {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    ["lighting_preset.label()", "lighting_preset.title()"]
        .iter()
        .flat_map(|form| code.match_indices(form))
        .filter(|&(at, _)| !inside_call(&code[..at]))
        .count()
}

#[test]
fn no_line_names_a_rig_without_looking_for_a_map() {
    for (code, count) in [
        ("lighting: scene.lighting_preset.label().to_string(),", 1),
        ("lighting_name(a, b); scene\n    .lighting_preset\n    .title()", 1),
        ("lighting_name(scene.lighting_preset.title(), None)", 0),
        (
            "lighting_name(\n    s.lighting_preset.label(),\n    s.map().as_deref(),\n)",
            0,
        ),
    ] {
        assert_eq!(bare_rig_words(code), count, "{code}");
    }

    let found: Vec<_> = production_sources()
        .iter()
        .filter(|file| FOLDERS.iter().any(|dir| file.path().starts_with(dir)))
        .map(|file| (file.path().to_owned(), bare_rig_words(&file.code())))
        .filter(|&(_, count)| count > 0)
        .collect();
    assert_eq!(found, [] as [(String, usize); 0]);
}
