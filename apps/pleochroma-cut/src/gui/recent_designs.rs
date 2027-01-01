//! The recent design files on screen: the whole list for File > Open Recent and the few rows of
//! the start card "Open Recent".

use crate::{MainWindow, RecentDesign, RecentDesignsModel};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::Path;

/// How many files the start card has room for.
const CARD_FILES: usize = 4;

/// The rows of the start card: the first [`CARD_FILES`] of `paths`.
fn card_rows(paths: &[String]) -> Vec<RecentDesign> {
    paths
        .iter()
        .take(CARD_FILES)
        .map(|path| card_row(path))
        .collect()
}

/// One row: the file's name and folder. A path without a file name shows whole as the name.
fn card_row(path: &str) -> RecentDesign {
    let file = Path::new(path);
    let Some(name) = file.file_name() else {
        return RecentDesign {
            path: path.into(),
            name: path.into(),
            folder: SharedString::new(),
        };
    };
    let folder = file.parent().map_or_default(Path::to_string_lossy);
    RecentDesign {
        path: path.into(),
        name: name.to_string_lossy().as_ref().into(),
        folder: folder.as_ref().into(),
    }
}

/// Puts the recent design files (newest first) into `MainWindow.recent_native_files` (File >
/// Open Recent) and into `RecentDesignsModel.shown` (the start card).
pub(in crate::gui) fn push(ui: &MainWindow, paths: &[String]) {
    let all: Vec<SharedString> = paths
        .iter()
        .map(|path| SharedString::from(path.as_str()))
        .collect();
    ui.set_recent_native_files(ModelRc::new(VecModel::from(all)));
    ui.global::<RecentDesignsModel>()
        .set_shown(ModelRc::new(VecModel::from(card_rows(paths))));
}

#[cfg(test)]
mod tests {
    use super::{card_rows, push};
    use crate::{MainWindow, RecentDesignsModel};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle as _, Model as _};
    use std::path::Path;

    #[test]
    fn the_card_shows_four_files_by_name_and_folder() {
        let folder = Path::new("designs").join("round");
        let path = folder.join("a.psdd").to_string_lossy().into_owned();
        let rows = card_rows(std::slice::from_ref(&path));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path.as_str(), path);
        assert_eq!(rows[0].name.as_str(), "a.psdd");
        assert_eq!(rows[0].folder.as_str(), folder.to_string_lossy());

        assert_eq!(card_rows(&[]), [] as [crate::RecentDesign; 0]);
        for (given, shown) in [(1, 1), (4, 4), (6, 4)] {
            let paths: Vec<String> = (0..given).map(|n| format!("{n}.psdd")).collect();
            let rows = card_rows(&paths);
            assert_eq!(rows.len(), shown, "{given} paths");
            for (row, path) in rows.iter().zip(&paths) {
                assert_eq!(row.path.as_str(), path, "{given} paths keep their order");
            }
        }

        for (path, name) in [("x.psdd", "x.psdd"), ("..", ".."), ("", "")] {
            let rows = card_rows(&[path.to_string()]);
            assert_eq!(rows[0].path.as_str(), path);
            assert_eq!(rows[0].name.as_str(), name, "{path:?}");
            assert_eq!(rows[0].folder.as_str(), "", "{path:?}");
        }
    }

    #[test]
    fn one_push_feeds_the_menu_and_the_card() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let six: Vec<String> = (1..=6).map(|n| format!("designs/{n}.psdd")).collect();
            push(&ui, &six);
            assert_eq!(ui.get_recent_native_files().row_count(), 6);
            let card = ui.global::<RecentDesignsModel>();
            assert_eq!(card.get_shown().row_count(), 4);

            push(&ui, &[]);
            assert_eq!(ui.get_recent_native_files().row_count(), 0);
            assert_eq!(card.get_shown().row_count(), 0);
        });
    }
}
