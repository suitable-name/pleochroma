//! The rows of the Photos step: every view's file names, frame counts and state.

use super::{State, file_name, to_i32};
use crate::{ImportSlot, gui::rough_colour::wizard::work::ViewFiles};
use std::path::PathBuf;

/// The names of `files` in their order, joined with commas.
fn names(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|path| file_name(path))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One row of the Photos step for every view: the names of its files, how many white and dark
/// frames it has and what was found.
#[must_use]
pub(super) fn slots(state: &State) -> Vec<ImportSlot> {
    let no_files = ViewFiles::default();
    (0..state.view_count())
        .map(|v| {
            let files = state.files.get(v).unwrap_or(&no_files);
            let status = match state.prepared.get(v).and_then(Option::as_ref) {
                Some(p) if p.is_cached() => format!(
                    "from the saved plan's cache, {:.0} % usable (load the photos and prepare to replace)",
                    p.usable_fraction() * 100.0
                ),
                Some(p) => format!("prepared, {:.0} % usable", p.usable_fraction() * 100.0),
                None if files.is_complete() => "ready to prepare".to_owned(),
                None => String::new(),
            };
            ImportSlot {
                name: state.view_name(v).into(),
                stone: files.stone.as_deref().map_or_default(file_name).into(),
                white: names(&files.white).into(),
                white_count: to_i32(files.white.len()),
                dark: names(&files.dark).into(),
                dark_count: to_i32(files.dark.len()),
                second: files.second.as_deref().map_or_default(file_name).into(),
                status: status.into(),
                active: v == state.active_view,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{PathBuf, State, ViewFiles, slots};
    use crate::gui::rough_colour::wizard::{
        test_fixtures::{image, ready_state},
        work::PreparedView,
    };
    use std::sync::Arc;

    #[test]
    fn a_second_white_frame_is_counted_and_named() {
        let paths = |list: &[&str]| -> Vec<PathBuf> { list.iter().map(PathBuf::from).collect() };
        let mut state = State::new();
        state.files[0] = ViewFiles {
            stone: Some("/x/s.png".into()),
            white: paths(&["/x/a.png", "/x/b.png"]),
            dark: paths(&["/x/d.png"]),
            second: Some("/x/t.png".into()),
        };
        let rows = slots(&state);
        assert_eq!(rows.len(), state.view_count());
        assert_eq!(rows[0].white.as_str(), "a.png, b.png");
        assert_eq!(rows[0].white_count, 2);
        assert_eq!(rows[0].dark.as_str(), "d.png");
        assert_eq!(rows[0].dark_count, 1);
        assert_eq!(rows[0].stone.as_str(), "s.png");
        assert_eq!(rows[0].second.as_str(), "t.png");
        assert_eq!(rows[0].status.as_str(), "ready to prepare");
        let empty = &rows[1];
        for text in [&empty.stone, &empty.white, &empty.dark, &empty.second, &empty.status] {
            assert_eq!(text.as_str(), "");
        }
        assert_eq!((empty.white_count, empty.dark_count), (0, 0));

        let mut state = ready_state();
        state.prepared[1] = Some(Arc::new(PreparedView::from_cache(1, "back", image(4, 3))));
        let rows = slots(&state);
        assert_eq!(rows.len(), state.view_count());
        for (row, start) in [(0, "prepared, "), (1, "from the saved plan's cache, ")] {
            let status = rows[row].status.as_str();
            assert!(status.starts_with(start), "{status}");
            assert!(status.contains(" % usable"), "{status}");
        }
    }
}
