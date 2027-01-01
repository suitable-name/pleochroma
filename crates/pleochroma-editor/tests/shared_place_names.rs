//! The shared sentences that send the material, color and girdle width to the Stone tab.
//!
//! Both front ends keep the material, color and girdle width controls on the Stone tab, so
//! the shared messages that mention them name the Stone tab and never the Design Settings
//! panel. The guard reads the production part of every editor file that holds one of those
//! messages.

use std::path::{Path, PathBuf};

fn crate_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(relative: &str) -> String {
    let path = crate_dir().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// `source` without its test module: everything before the last `#[cfg(test)]`.
fn production(source: &str) -> &str {
    source
        .rsplit_once("#[cfg(test)]")
        .map_or(source, |(before, _)| before)
}

#[test]
fn no_shared_message_sends_the_material_to_design_settings() {
    let files = [
        ("src/optimize_view.rs", "pub fn tone_scale_note"),
        ("src/material_lookup.rs", "pub fn applied_material_guess"),
        (
            "src/material_lookup/resolution.rs",
            "impl fmt::Display for MaterialProblem",
        ),
        ("src/material.rs", "pub fn renamed_materials_sentence"),
    ];
    for (relative, anchor) in files {
        let source = read(relative);
        let code = production(&source);
        assert!(
            code.contains(anchor),
            "{relative}: the production part lacks `{anchor}`, so the guard read the wrong text"
        );
        assert!(
            !code.contains("Design Settings"),
            "{relative}: a shared message sends the material, color or width to Design Settings"
        );
        assert!(
            code.contains("Stone tab"),
            "{relative}: no shared message in the production part names the Stone tab"
        );
    }
}
