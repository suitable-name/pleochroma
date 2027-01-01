//! What the HDR map row of the Lighting tab says, and the one function that shows it.

use super::{SESSION, Session};
use crate::{MainWindow, SettingsModel, ViewportModel};
use pleochroma::renderer::env_map::EnvironmentMap;
use slint::ComponentHandle;
use std::path::Path;

/// The HDR map row: the file name, the loaded flag and the status line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::gui) enum MapLine {
    /// The studio rig, nothing to say.
    #[default]
    Studio,
    /// No map; a sentence says what is on its way or why it failed.
    Remark(String),
    /// A map is in use.
    Loaded {
        path: String,
        width: usize,
        height: usize,
    },
}

impl MapLine {
    /// The row of `map`, decoded from the file at `path`.
    #[must_use]
    pub(in crate::gui) fn loaded(map: &EnvironmentMap, path: &str) -> Self {
        Self::Loaded {
            path: path.to_owned(),
            width: map.width(),
            height: map.height(),
        }
    }

    /// The file name of the loaded map; empty without a map.
    #[must_use]
    pub(in crate::gui) fn name(&self) -> String {
        match self {
            Self::Loaded { path, .. } => Path::new(path).file_name().map_or_else(
                || path.clone(),
                |name| name.to_string_lossy().into_owned(),
            ),
            Self::Studio | Self::Remark(_) => String::new(),
        }
    }

    /// The status line, followed by `later`, the sentence about a choice that waits.
    #[must_use]
    pub(in crate::gui) fn status(&self, later: Option<&str>) -> String {
        let line = match self {
            Self::Studio => String::new(),
            Self::Remark(text) => text.clone(),
            Self::Loaded { width, height, .. } => {
                format!("Loaded: {} ({width}\u{d7}{height})", self.name())
            }
        };
        match later {
            None => line,
            Some(note) if line.is_empty() => note.to_owned(),
            Some(note) => format!("{line}. {note}"),
        }
    }
}

impl Session {
    /// Stores what the HDR map row says. Only a map that is shown moves the folder of the file
    /// dialog.
    fn note_map(&mut self, line: MapLine) {
        if let MapLine::Loaded { path, .. } = &line {
            self.last_map.clone_from(path);
        }
        self.shown_map = line;
    }
}

/// The file of the HDR map shown last; empty when there was none.
#[must_use]
pub(in crate::gui) fn last_map_path() -> String {
    SESSION.with(|session| session.last_map.clone())
}

/// Sets the file of the HDR map shown last, for the start of the program.
pub(in crate::gui) fn remember_map_path(path: &str) {
    SESSION.with_mut(|session| path.clone_into(&mut session.last_map));
}

/// Shows `line` in the HDR map row and remembers it, with the sentence about a choice waiting
/// behind a design's lighting if there is one.
pub(in crate::gui) fn show_map_line(ui: &MainWindow, line: MapLine) {
    // The borrow of the session ends before a property is set.
    let later = SESSION.with(|session| {
        session
            .normal
            .as_ref()
            .and_then(|normal| normal.later)
    });
    let settings = ui.global::<SettingsModel>();
    settings.set_env_map_status(line.status(later).into());
    settings.set_env_map_loaded(matches!(line, MapLine::Loaded { .. }));
    ui.global::<ViewportModel>()
        .set_env_map_name(line.name().into());
    SESSION.with_mut(|session| session.note_map(line));
}

/// What the HDR map row says, without the sentence about a waiting choice.
#[must_use]
pub(in crate::gui) fn shown_map_line() -> MapLine {
    SESSION.with(|session| session.shown_map.clone())
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            MAP_LATER, Session, begin_override, handles, keep_loaded_map, restore_normal_lighting,
            setup_design_lighting_callbacks, show_job_lighting, tests::tent,
        },
        MapLine, last_map_path, show_map_line, shown_map_line,
    };
    use crate::{
        MainWindow, SettingsModel, ViewportModel,
        bridge::render_thread::RenderContext,
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma::renderer::env_map::EnvironmentMap;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_row_is_written_from_the_map() {
        let map = EnvironmentMap::uniform(64, 32, [1.0, 1.0, 1.0]);
        let note = "It waits (now).";
        let rows = [
            (
                MapLine::loaded(&map, "C:/maps/studio (v2).hdr"),
                "studio (v2).hdr",
                "Loaded: studio (v2).hdr (64\u{d7}32)",
                "Loaded: studio (v2).hdr (64\u{d7}32). It waits (now).",
            ),
            (
                MapLine::loaded(&map, ".."),
                "..",
                "Loaded: .. (64\u{d7}32)",
                "Loaded: .. (64\u{d7}32). It waits (now).",
            ),
            (
                MapLine::Remark("No file".into()),
                "",
                "No file",
                "No file. It waits (now).",
            ),
            (MapLine::Studio, "", "", "It waits (now)."),
            (
                MapLine::loaded(&map, "C:/maps/a (1) (2).hdr"),
                "a (1) (2).hdr",
                "Loaded: a (1) (2).hdr (64\u{d7}32)",
                "Loaded: a (1) (2).hdr (64\u{d7}32). It waits (now).",
            ),
        ];
        for (line, name, plain, noted) in rows {
            assert_eq!(line.name(), name, "{line:?}");
            assert_eq!(line.status(None), plain, "{line:?}");
            assert_eq!(line.status(Some(note)), noted, "{line:?}");
        }
        assert_eq!(MapLine::default(), MapLine::Studio);
    }

    #[test]
    fn the_file_dialog_opens_in_the_folder_of_the_map_shown_last() {
        let loaded = |path: &str| MapLine::Loaded {
            path: path.to_owned(),
            width: 4,
            height: 2,
        };
        let failed = || MapLine::Remark("Could not read b.hdr".into());
        let rows = [
            (MapLine::Studio, ""),
            (failed(), ""),
            (loaded("C:/maps/a.hdr"), "C:/maps/a.hdr"),
            (failed(), "C:/maps/a.hdr"),
            (MapLine::Studio, "C:/maps/a.hdr"),
            (loaded("D:/b.hdr"), "D:/b.hdr"),
        ];
        let mut session = Session::default();
        for (line, kept) in rows {
            session.note_map(line.clone());
            assert_eq!(session.last_map, kept, "{line:?}");
            assert_eq!(session.shown_map, line);
        }
    }

    /// The status, the loaded flag, the name and the folder's file of the row.
    fn row(ui: &MainWindow) -> (String, bool, String, String) {
        let settings = ui.global::<SettingsModel>();
        (
            settings.get_env_map_status().to_string(),
            settings.get_env_map_loaded(),
            ui.global::<ViewportModel>().get_env_map_name().to_string(),
            last_map_path(),
        )
    }

    fn says(status: &str, loaded: bool, name: &str, path: &str) -> (String, bool, String, String) {
        (status.to_owned(), loaded, name.to_owned(), path.to_owned())
    }

    #[test]
    fn the_row_shows_the_line_and_the_waiting_choice() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            setup_design_lighting_callbacks(&ui, &ctx, &store);
            let handles = handles().expect("just set");
            let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]));

            show_map_line(&ui, MapLine::loaded(&map, "C:/m/n.hdr"));
            assert_eq!(
                row(&ui),
                says("Loaded: n.hdr (2\u{d7}2)", true, "n.hdr", "C:/m/n.hdr")
            );
            show_map_line(&ui, MapLine::Remark("No file".into()));
            assert_eq!(row(&ui), says("No file", false, "", "C:/m/n.hdr"));
            show_map_line(&ui, MapLine::Studio);
            assert_eq!(row(&ui), says("", false, "", "C:/m/n.hdr"));

            show_map_line(&ui, MapLine::loaded(&map, "C:/m/n.hdr"));
            begin_override(&ui, &handles);
            show_map_line(&ui, MapLine::loaded(&map, "C:/m/d.hdr"));
            keep_loaded_map(&ui, &map, "C:/m/late.hdr");
            let waiting = format!("Loaded: d.hdr (2\u{d7}2). {MAP_LATER}");
            assert_eq!(row(&ui), says(&waiting, true, "d.hdr", "C:/m/d.hdr"));

            show_job_lighting(&ui, &tent(), true);
            assert_eq!(row(&ui), says(MAP_LATER, false, "", "C:/m/d.hdr"));

            restore_normal_lighting(&ui, &handles);
            assert_eq!(
                row(&ui),
                says(
                    "Loaded: late.hdr (2\u{d7}2)",
                    true,
                    "late.hdr",
                    "C:/m/late.hdr"
                )
            );
            assert_eq!(shown_map_line(), MapLine::loaded(&map, "C:/m/late.hdr"));
        });
    }
}
