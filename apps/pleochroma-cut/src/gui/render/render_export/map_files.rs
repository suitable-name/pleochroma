//! What the disk said about the HDR maps the lightings of one export name. A share that does
//! not answer can take very long, so the files are looked at once per export on a thread of
//! their own, and the pictures are laid out from the answer without touching the disk.

use super::preset_maps::{self, PendingMap};
use crate::{
    ExportModel, MainWindow,
    gui::{
        background::{self, Lost},
        window_thread,
    },
    settings::LightingPreset,
};
use slint::ComponentHandle;
use std::collections::{BTreeSet, HashMap};

/// What the disk said about the HDR maps of one export, by the path the lighting names: the
/// canonical key, or why the file cannot be a map.
#[derive(Debug, Clone, Default)]
pub(in crate::gui) struct MapFiles(HashMap<String, Result<String, String>>);

impl MapFiles {
    /// Looks at every path. Asks the disk: for a worker only.
    pub(in crate::gui) fn look(paths: &BTreeSet<String>) -> Self {
        window_thread::note_blocking("a look at HDR map files");
        Self(
            paths
                .iter()
                .map(|path| {
                    let found = check_map_file(path).map(|()| canonical_key(path));
                    (path.clone(), found)
                })
                .collect(),
        )
    }

    /// The map a picture lit from `path` still has to decode. A path that was not looked at is
    /// its own key: the decode says then what is wrong.
    ///
    /// # Errors
    ///
    /// Why the file cannot be a map.
    pub(in crate::gui) fn pending(&self, path: &str) -> Result<PendingMap, String> {
        let key = match self.0.get(path) {
            Some(found) => found.clone()?,
            None => path.to_owned(),
        };
        Ok(PendingMap {
            path: path.to_owned(),
            key,
        })
    }

    /// The canonical key of `path`; `None` when it was not looked at or is no map.
    #[cfg(test)]
    #[must_use]
    pub(in crate::gui) fn key(&self, path: &str) -> Option<&str> {
        self.0.get(path)?.as_deref().ok()
    }
}

/// The key two spellings of one file share: its canonical path, or the given path when the file
/// cannot be canonicalized.
fn canonical_key(path: &str) -> String {
    std::fs::canonicalize(path).map_or_else(
        |_| path.to_owned(),
        |canonical| canonical.to_string_lossy().into_owned(),
    )
}

/// The cheap check that decides, without decoding, whether the file can be a map at all.
///
/// # Errors
///
/// A sentence when the file is missing, unreadable or no file.
fn check_map_file(path: &str) -> Result<(), String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err("it is not a file".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// The paths to look at: the map of every lighting.
fn wanted_paths(presets: &[LightingPreset]) -> BTreeSet<String> {
    presets.iter().filter_map(preset_maps::map_path).collect()
}

/// The answer of the look, or the sentence for a look that was lost.
fn landed(answer: Result<MapFiles, Lost>) -> Result<MapFiles, String> {
    answer.map_err(|lost| lost.sentence("The HDR maps could not be checked"))
}

/// Looks at the map files of `presets` on a thread and hands the answer to `then` on the window
/// thread. With no map to look at, `then` runs at once.
pub(in crate::gui) fn look_then(
    ui: &MainWindow,
    presets: &[LightingPreset],
    then: impl FnOnce(&MainWindow, Result<MapFiles, String>) + 'static,
) {
    let paths = wanted_paths(presets);
    if paths.is_empty() {
        then(ui, Ok(MapFiles::default()));
        return;
    }
    let model = ui.global::<ExportModel>();
    model.set_has_error(false);
    model.set_status_message("Checking the HDR maps...".into());
    background::run_in_background(
        "export-map-check",
        ui,
        move || {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::EXPORT_MAP_CHECKS.wait();
            MapFiles::look(&paths)
        },
        move |ui, answer| then(ui, landed(answer)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::built_in_presets;
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::Cell, rc::Rc};

    fn lighting(map: Option<&str>) -> LightingPreset {
        let mut preset = built_in_presets().remove(0);
        preset.env_map_path = map.map(str::to_owned);
        preset
    }

    #[test]
    fn the_look_says_which_files_are_maps_and_which_are_one() {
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
        let folder = dir.path().to_string_lossy().into_owned();
        let none = dir.path().join("none.hdr").to_string_lossy().into_owned();
        let paths: BTreeSet<String> = [&plain, &dotted, &folder, &none]
            .into_iter()
            .cloned()
            .collect();
        let files = MapFiles::look(&paths);

        let first = files.pending(&plain).expect("a file");
        let second = files.pending(&dotted).expect("a file");
        assert_eq!(first.key, second.key);
        assert_eq!((first.path, second.path), (plain.clone(), dotted.clone()));
        assert_eq!(files.key(&plain), files.key(&dotted));
        assert!(files.key(&plain).is_some());
        assert_eq!(
            files.pending(&folder).err().as_deref(),
            Some("it is not a file")
        );
        assert!(files.pending(&none).is_err());
        assert_eq!((files.key(&folder), files.key(&none)), (None, None));
        let unseen = files.pending("unseen.hdr").expect("not looked at");
        assert_eq!(
            (unseen.key.as_str(), unseen.path.as_str()),
            ("unseen.hdr", "unseen.hdr")
        );
        assert_eq!(files.key("unseen.hdr"), None);
    }

    #[test]
    fn only_lightings_with_a_map_make_the_disk_be_asked() {
        assert!(wanted_paths(&[]).is_empty());
        assert!(wanted_paths(&[lighting(None)]).is_empty());
        let wanted = wanted_paths(&[
            lighting(Some("a.hdr")),
            lighting(Some("a.hdr")),
            lighting(Some("b.hdr")),
        ]);
        assert_eq!(wanted.into_iter().collect::<Vec<_>>(), ["a.hdr", "b.hdr"]);
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            ui.global::<ExportModel>().set_status_message("kept".into());
            let ran = Rc::new(Cell::new(false));
            let seen = Rc::clone(&ran);
            look_then(&ui, &[], move |_, files| seen.set(files.is_ok()));
            assert!(ran.get());
            assert_eq!(ui.global::<ExportModel>().get_status_message(), "kept");
        });
    }

    #[test]
    fn a_look_that_was_lost_ends_the_press_with_a_reason() {
        for lost in [Lost::NotStarted("no threads".into()), Lost::Panicked] {
            let text = landed(Err(lost)).expect_err("lost");
            assert!(
                text.starts_with("The HDR maps could not be checked"),
                "{text}"
            );
        }
        assert!(landed(Ok(MapFiles::default())).is_ok());
    }
}
