//! Helpers shared by the browser source tests: where the web app lives and how its
//! sources are read.
//!
//! The sources are found next to this crate (`../../apps/pleochroma-web`); a copy of the
//! crate without them (a packaged crate) skips the checks.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The web app's folder, or `None` when this crate was built without the workspace around it.
pub fn web_app() -> Option<PathBuf> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-web");
    app.join("src").is_dir().then_some(app)
}

/// Every file under `dir` with the extension `extension`, appended to `found`.
fn collect(dir: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, extension, found);
        } else if path.extension().is_some_and(|ext| ext == extension) {
            found.push(path);
        }
    }
}

/// The text of every file with `extension` under `folder` of the web app, with its path
/// relative to the app and `/` as the separator.
pub fn sources(app: &Path, folder: &str, extension: &str) -> Vec<(String, String)> {
    let mut paths = Vec::new();
    collect(&app.join(folder), extension, &mut paths);
    assert!(!paths.is_empty(), "no .{extension} files under {folder}/");
    paths
        .iter()
        .map(|path| {
            let text = fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            let relative = path
                .strip_prefix(app)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            (relative, text)
        })
        .collect()
}
