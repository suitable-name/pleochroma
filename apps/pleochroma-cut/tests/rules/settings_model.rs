//! Rules for the source of the settings model: each value has one check, and no setting is
//! kept beside the settings.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::assert_breaches_allowed;

use crate::hits;

/// The check of the settings file.
const CHECK: &str = "src/settings/model/normalization.rs";

fn assert_absent_from_the_check(forms: &[&str]) {
    let check = source(CHECK).without_test_items(&[]);
    assert_breaches_allowed(&hits("settings_model", &check, forms), &[]);
}

#[test]
fn the_check_of_the_settings_lists_no_output_field() {
    assert_absent_from_the_check(&["normalize_output", "tilt_video.", "output.still"]);
}

#[test]
fn the_check_holds_no_copy_of_the_lighting_limits() {
    assert_absent_from_the_check(&[".rem_euclid(", "PITCH_RANGE_RAD", "clamp_surface_glare("]);
}

/// Whether `line` (trimmed) begins a `use` statement.
fn begins_use(line: &str) -> bool {
    line.starts_with("use ")
        || line.starts_with("pub use ")
        || (line.starts_with("pub(") && line.contains(") use "))
}

/// `code` without its `use` statements.
fn without_uses(code: &str) -> String {
    let mut kept = String::new();
    let mut inside = false;
    for line in code.lines() {
        inside |= begins_use(line.trim_start());
        if !inside {
            kept.push_str(line);
            kept.push('\n');
        }
        inside &= !line.contains(';');
    }
    kept
}

#[test]
fn the_disk_limit_has_three_limiters() {
    let name = "clamp_path_cache_disk_limit_gb";
    let mut found: Vec<(String, usize)> = production_sources()
        .iter()
        .filter_map(|file| {
            let code = without_uses(&file.without_test_items(&[]).code());
            let count = code.matches(name).count();
            (count > 0).then(|| (file.path().to_owned(), count))
        })
        .collect();
    found.sort();
    // The definition, the check, the direct read of the file and the save from the screen.
    let expected = [
        "src/gui/preferences/path_cache.rs",
        "src/settings/model/app_settings.rs",
        "src/settings/model/normalization.rs",
        "src/settings/store.rs",
    ]
    .map(|path| (path.to_owned(), 1));
    assert_eq!(found, expected);
}

/// Whether `line` declares a static, at any visibility.
fn declares_static(line: &str) -> bool {
    let line = line.trim_start();
    let line = ["pub(crate) ", "pub(super) ", "pub "]
        .iter()
        .find_map(|visibility| line.strip_prefix(visibility))
        .unwrap_or(line);
    line.starts_with("static ")
}

#[test]
fn no_setting_lives_in_a_static() {
    for file in production_sources() {
        let found = hits("settings_model", &file, &["current_faceting_machine"]);
        assert_breaches_allowed(&found, &[]);
    }
    let statics: Vec<String> = sources("src/settings/model", "rs")
        .iter()
        .flat_map(|file| {
            let code = file.code();
            code.lines()
                .filter(|line| declares_static(line))
                .map(|line| format!("{}: {}", file.path(), line.trim()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(statics, [] as [String; 0]);
}
