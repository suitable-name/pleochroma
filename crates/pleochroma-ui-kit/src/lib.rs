//! The shared Slint UI kit of the Pleochroma apps.
//!
//! The crate holds the kit's `.slint` sources: the dark `Theme` tokens, the `PleoPalette`
//! colors, the figure and glass components and the `Kit*` widgets (`ui/theme.slint`,
//! `ui/shared/*`, `ui/components/kit/*`). Pleochroma Cut, the coordinator and the Android
//! app all import them, so a packaged app crate no longer reaches into another app's
//! folder. The crate also holds what the build scripts of the apps share.
//! With the feature `rows` it also holds the helpers that bring a Slint list up to date,
//! and with the feature `keyboard` the reader of what holds the keyboard in a window.
//!
//! An app's build script registers the kit as the Slint library [`LIBRARY`]:
//!
//! ```text
//! slint_build::CompilerConfiguration::new()
//!     .with_library_paths(pleochroma_ui_kit::library_paths())
//! ```
//!
//! and its `.slint` files import from it, for example
//! `import { Theme } from "@pleochroma-kit/theme.slint";`.
//!
//! The map holds one entry, the library name and the folder of the `.slint` files:
//!
//! ```
//! let paths = pleochroma_ui_kit::library_paths();
//! assert_eq!(paths[pleochroma_ui_kit::LIBRARY], pleochroma_ui_kit::ui_dir());
//! ```

#[cfg(any(feature = "keyboard", test))]
pub mod keyboard;
#[cfg(any(feature = "rows", test))]
pub mod rows;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// The library name the kit is imported under (`@pleochroma-kit/...`).
pub const LIBRARY: &str = "pleochroma-kit";

/// The folder holding the kit's `.slint` files.
#[must_use]
pub fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// The library map for `CompilerConfiguration::with_library_paths`: [`LIBRARY`] to [`ui_dir`].
#[must_use]
pub fn library_paths() -> HashMap<String, PathBuf> {
    HashMap::from([(LIBRARY.to_string(), ui_dir())])
}

/// The path a build script watches for `wanted` (relative to `base`): `wanted`, or its nearest
/// parent that exists.
///
/// Cargo runs a build script again on every build while a watched path is missing.
#[must_use]
pub fn watched_path(base: &Path, wanted: &str) -> PathBuf {
    Path::new(wanted)
        .ancestors()
        .find(|ancestor| !ancestor.as_os_str().is_empty() && base.join(ancestor).exists())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::watched_path;

    #[test]
    fn a_missing_folder_is_watched_through_its_parent() {
        let base = std::env::temp_dir().join(format!(
            "pleochroma-ui-kit-{}-a_missing_folder_is_watched_through_its_parent",
            std::process::id()
        ));
        fs::create_dir_all(&base).unwrap();
        assert_eq!(watched_path(&base, "assets/help"), Path::new("."));
        fs::create_dir(base.join("assets")).unwrap();
        assert_eq!(watched_path(&base, "assets/help"), Path::new("assets"));
        fs::create_dir(base.join("assets/help")).unwrap();
        assert_eq!(watched_path(&base, "assets/help"), Path::new("assets/help"));
        fs::remove_dir(base.join("assets/help")).unwrap();
        assert_eq!(watched_path(&base, "assets/icon.png"), Path::new("assets"));
        assert_eq!(
            watched_path(&base.join("missing"), "assets/help"),
            Path::new(".")
        );
        fs::remove_dir_all(&base).unwrap();
    }
}
