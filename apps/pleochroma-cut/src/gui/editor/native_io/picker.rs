//! File pickers off the UI thread. Every save and open dialog of this module builds a
//! [`PickKind`] and passes a continuation to [`pick_file`].

use super::design_paths::design_file_name_for;
use crate::{
    MainWindow,
    gui::{
        editor::state::EditorState,
        exports_folder::exports_folder,
        pickers::{PickerFilter, PickerKind, PickerRequest, all_designs_filter, pick},
    },
};
use pleochroma_editor::files::suggested_asc_file_name;
use pleochroma_formats::native::design::{DESIGN_EXTENSION, DESIGN_FILE_DESCRIPTION};
use std::path::PathBuf;

// --- File pickers off the UI thread -----------------------------------------
//
// The picker machinery lives in `gui::pickers`, the one place the `rfd` file dialog is
// built. `PickKind`/`pick_file` translate into its `PickerRequest`.

/// Which native picker [`pick_file`] should show -- one entry per save/open
/// dialog this module's own write/export/open paths need, translated to a
/// [`crate::gui::pickers::PickerRequest`] by [`pick_file`] itself.
pub(super) enum PickKind {
    /// "Save" / "Save As...": the `.psdd` design-file save-as picker.
    SaveDesign { default_name: String },
    /// "Export Edited .asc": the `.asc` save-as picker.
    SaveAsc { default_name: String },
    /// "Export as Gem Cut Studio (.gcs)...": the `.gcs` save-as picker.
    SaveGcs { default_name: String },
    /// "Export Cutting Sheet (HTML)...": the `.html` save-as picker.
    SaveCuttingSheet { default_name: String },
    /// "Export Cutting Sheet (PDF)...": the `.pdf` save-as picker.
    SaveCuttingSheetPdf { default_name: String },
    /// "Export Diagram": the `.png` save-as picker.
    SaveDiagram { default_name: String },
    /// "Open": accepts a `.psdd` design file, a bare `.asc`, or a `.gem`/`.gcs` design
    /// (converted to `.asc` on open).
    OpenDesign,
}

/// The request of the dialog `kind`.
fn request_for(kind: PickKind) -> PickerRequest {
    let save = |filter: PickerFilter, default_name: String, start_at: Option<PathBuf>| {
        PickerRequest {
            kind: PickerKind::SaveFile,
            title: None,
            filters: vec![filter],
            default_file_name: Some(default_name),
            start_at,
        }
    };
    let design = || PickerFilter::named(DESIGN_FILE_DESCRIPTION, &[DESIGN_EXTENSION]);
    let asc = || PickerFilter::named("GemCAD cutting instructions", &["asc"]);
    let gcs = || PickerFilter::named("Gem Cut Studio design", &["gcs"]);
    match kind {
        PickKind::SaveDesign { default_name } => save(
            design(),
            default_name,
            // Where the design was last opened from, else the exports folder.
            super::suggested_save_dir().or_else(|| Some(exports_folder())),
        ),
        PickKind::SaveAsc { default_name } => save(asc(), default_name, Some(exports_folder())),
        PickKind::SaveGcs { default_name } => save(gcs(), default_name, Some(exports_folder())),
        // Each cutting-sheet item offers its own file type only. The written format still
        // follows the picked name (`cut_sheet::write_cutting_sheet_with`): a name typed with
        // `.pdf` in the HTML dialog writes the PDF.
        PickKind::SaveCuttingSheet { default_name } => save(
            PickerFilter::named("Cutting sheet", &["html"]),
            default_name,
            None,
        ),
        PickKind::SaveCuttingSheetPdf { default_name } => save(
            PickerFilter::named("Cutting sheet", &["pdf"]),
            default_name,
            None,
        ),
        PickKind::SaveDiagram { default_name } => save(
            PickerFilter::named("Diagram", &["png"]),
            default_name,
            None,
        ),
        PickKind::OpenDesign => PickerRequest {
            kind: PickerKind::OpenFile,
            title: Some("Open Design".to_string()),
            filters: vec![
                all_designs_filter(),
                design(),
                asc(),
                PickerFilter::named("GemCAD design", &["gem"]),
                gcs(),
            ],
            default_file_name: None,
            start_at: None,
        },
    }
}

/// Shows the dialog of `kind` via [`crate::gui::pickers::pick`] -- the one entry point every
/// native file picker in this module uses. `state` must never be borrowed across a call to
/// this function -- every call site picks first, then borrows, never the other way around.
pub(super) fn pick_file(
    ui: &MainWindow,
    kind: PickKind,
    on_done: impl FnOnce(&MainWindow, Option<PathBuf>) + 'static,
) {
    pick(ui, request_for(kind), on_done);
}

/// The file name an Export or Save dialog defaults to: the editor's rule
/// ([`suggested_asc_file_name`]) on the design's recorded name and headers. Shared by the
/// Export and Save dialogs so they propose the same name.
pub(super) fn suggested_file_name(st: &EditorState) -> String {
    suggested_asc_file_name(st.asc_filename.as_deref(), &st.design.meta.headers)
}

/// The file name a Save/Save As dialog should default to: the design's own name with
/// the `.psdd` extension (`foo.asc` -> `foo.psdd`). Derived from
/// [`suggested_file_name`], so the two dialogs stay in step apart from the extension.
pub(super) fn suggested_design_file_name(st: &EditorState) -> String {
    design_file_name_for(&suggested_file_name(st))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::library::local::ForeignFormat;
    use pleochroma_formats::native::design::is_design_path;
    use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

    /// The dialogs name a design by the editor's rule: the first header that is not blank, made
    /// safe as a file name; a recorded name stays as it is.
    #[test]
    fn the_suggested_name_follows_the_editors_rule() {
        let mut state = EditorState::fresh();
        state.design.meta.headers = vec![" ".to_owned(), "CON".to_owned()];
        assert_eq!(suggested_file_name(&state), "_CON.asc");
        state.design.meta.headers = vec!["a:b...".to_owned()];
        assert_eq!(suggested_file_name(&state), "a_b.asc");
        state.asc_filename = Some("recorded.ASC".to_owned());
        assert_eq!(suggested_file_name(&state), "recorded.ASC");
        state.asc_filename = None;
        state.design.meta.headers = Vec::new();
        assert_eq!(suggested_file_name(&state), "edited_design.asc");
    }

    /// Every Save dialog of the editor, by the name it proposes.
    fn save_kinds() -> [PickKind; 6] {
        let name = || "x".to_owned();
        [
            PickKind::SaveDesign {
                default_name: name(),
            },
            PickKind::SaveAsc {
                default_name: name(),
            },
            PickKind::SaveGcs {
                default_name: name(),
            },
            PickKind::SaveCuttingSheet {
                default_name: name(),
            },
            PickKind::SaveCuttingSheetPdf {
                default_name: name(),
            },
            PickKind::SaveDiagram {
                default_name: name(),
            },
        ]
    }

    #[test]
    fn the_open_dialog_starts_with_every_file_it_can_read() {
        let filters = request_for(PickKind::OpenDesign).filters;
        let (all, singles) = filters.split_first().expect("filters");
        assert_eq!(all.label, "Designs (*.psdd, *.asc, *.gem, *.gcs)");
        let everything: BTreeSet<&String> = all.extensions.iter().collect();
        let union: BTreeSet<&String> = singles
            .iter()
            .flat_map(|filter| &filter.extensions)
            .collect();
        assert_eq!(everything, union);
        for extension in &all.extensions {
            let path = PathBuf::from(format!("x.{extension}"));
            assert!(
                is_design_path(&path)
                    || ForeignFormat::from_path(&path).is_some()
                    || extension == "asc",
                "{extension} is not read"
            );
        }
        let labels: Vec<&str> = singles.iter().map(|filter| filter.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Pleochroma design file (*.psdd)",
                "GemCAD cutting instructions (*.asc)",
                "GemCAD design (*.gem)",
                "Gem Cut Studio design (*.gcs)",
            ]
        );
    }

    #[test]
    fn all_filter_labels_name_their_patterns() {
        let mut labels = Vec::new();
        for kind in save_kinds() {
            let request = request_for(kind);
            assert!(matches!(request.kind, PickerKind::SaveFile));
            assert_eq!(request.default_file_name.as_deref(), Some("x"));
            for filter in &request.filters {
                let what = filter.label.split(" (").next().unwrap_or_default();
                let extensions: Vec<&str> =
                    filter.extensions.iter().map(String::as_str).collect();
                assert_eq!(filter.label, PickerFilter::named(what, &extensions).label);
                labels.push(filter.label.clone());
            }
        }
        assert_eq!(
            labels,
            [
                "Pleochroma design file (*.psdd)",
                "GemCAD cutting instructions (*.asc)",
                "Gem Cut Studio design (*.gcs)",
                "Cutting sheet (*.html)",
                "Cutting sheet (*.pdf)",
                "Diagram (*.png)",
            ]
        );
        let open = request_for(PickKind::OpenDesign);
        assert!(matches!(open.kind, PickerKind::OpenFile));
        assert_eq!(open.default_file_name, None);
        assert_eq!(open.title.as_deref(), Some("Open Design"));
    }

    #[test]
    fn no_dialog_gets_a_relative_start_folder() {
        for (number, kind) in save_kinds().into_iter().enumerate() {
            let start_at = request_for(kind).start_at;
            // The first three start in the exports folder, sheets and diagram nowhere.
            if number < 3 {
                assert!(start_at.is_some_and(|path| path.is_absolute()), "{number}");
            } else {
                assert_eq!(start_at, None, "{number}");
            }
        }
        assert_eq!(request_for(PickKind::OpenDesign).start_at, None);

        let state = Rc::new(RefCell::new(EditorState::fresh()));
        state
            .borrow_mut()
            .set_native_location(None, Some("/d".into()));
        super::super::remember_editor_state(&state);
        let request = request_for(PickKind::SaveDesign {
            default_name: "x".to_owned(),
        });
        assert_eq!(request.start_at, Some(PathBuf::from("/d")));
        crate::gui::window_local::release_all();
    }
}
