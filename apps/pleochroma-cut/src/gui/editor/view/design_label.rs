//! The design's name as the status strip and the title row show it.
//!
//! This is the design file the design was opened from or saved to (`tutorial-design.psdd`),
//! not the cutting-schedule name (`tutorial-design.asc`) the editor keeps internally.

use super::state::{EditorState, design_label_text};
use crate::{bridge::render_thread::DesignNames, gui::editor::auto_solve};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, native::DesignMetadata};
use pleochroma_editor::cut_sheet::SheetDetails;
use pleochroma_formats::native::design::DESIGN_EXTENSION_DOTTED;
use std::path::Path;

/// `schedule_name`'s file stem (`foo.asc` -> `foo`); a name with no extension is its own stem.
fn stem_of(name: &str) -> &str {
    Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name)
}

/// The label for a design recorded as `schedule_name` (`foo.asc`, `None` for a new,
/// never-saved design) whose design file is `file`, if it has one.
///
/// The file's own name, with its real extension, when `file` names this design: its stem
/// equals the schedule name's stem (compared case-insensitively). The supplied file
/// is already owned by the installed document. Otherwise the label keeps the schedule name, or
/// "Untitled design" when there is none -- the `.asc` name stays the name of the
/// cutting-schedule export only.
#[must_use]
pub(super) fn design_label_for(schedule_name: Option<&str>, file: Option<&Path>) -> String {
    let file_name = schedule_name.zip(file).and_then(|(schedule, file)| {
        let stem = file.file_stem()?.to_str()?;
        let name = file.file_name()?.to_str()?;
        stem.eq_ignore_ascii_case(stem_of(schedule)).then_some(name)
    });
    file_name.map_or_else(|| design_label_text(schedule_name), str::to_string)
}

/// [`design_label_for`] for the live editor: the design file `native_io` remembers.
#[must_use]
pub(in crate::gui::editor) fn design_label(state: &EditorState) -> String {
    design_label_for(state.asc_filename.as_deref(), state.native_path())
}

/// The open design's names for a file or a render job; `None` without a design, or while an
/// edit holds the editor state.
#[must_use]
pub(in crate::gui) fn open_design_names(custom: &[GemMaterial]) -> Option<DesignNames> {
    let state = auto_solve::editor_state()?;
    let st = state.try_borrow().ok()?;
    let names = names_of(
        &design_label(&st),
        &st.design,
        &st.file_metadata_for_write(),
        custom,
    );
    Some(names)
}

/// The names of `design`, shown as `label` in the title row: the title is the label without
/// its extension, designer and shape are what the cutting sheet prints, and the refractive
/// index has three decimals like the sheet's.
fn names_of(
    label: &str,
    design: &Design,
    metadata: &DesignMetadata,
    custom: &[GemMaterial],
) -> DesignNames {
    let sheet = SheetDetails::from_metadata(design, metadata, "");
    DesignNames {
        title: without_design_extension(label).to_string(),
        designer: sheet.author,
        shape: sheet.shape,
        ri: format!("{:.3}", design.effective_refractive_index_with(custom)),
    }
}

/// `label` without a final `.psdd` or `.asc`, in any letter case. One extension only.
fn without_design_extension(label: &str) -> &str {
    [DESIGN_EXTENSION_DOTTED, ".asc"]
        .iter()
        .find_map(|extension| {
            let at = label.len().checked_sub(extension.len())?;
            let (stem, end) = (label.get(..at)?, label.get(at..)?);
            (!stem.is_empty() && end.eq_ignore_ascii_case(extension)).then_some(stem)
        })
        .unwrap_or(label)
}

#[cfg(test)]
mod tests {
    use super::{
        DesignMetadata, EditorState, auto_solve, design_label_for, names_of, open_design_names,
        without_design_extension,
    };
    use std::{cell::RefCell, path::Path, rc::Rc};

    #[test]
    fn an_open_design_is_named_like_its_title_row() {
        for (label, title) in [
            ("my-oval.psdd", "my-oval"),
            ("catalog.ASC", "catalog"),
            ("a.asc.psdd", "a.asc"),
            ("v1.2", "v1.2"),
            (".psdd", ".psdd"),
            ("\u{e9}", "\u{e9}"),
            ("Untitled design", "Untitled design"),
        ] {
            assert_eq!(without_design_extension(label), title, "{label}");
        }

        let mut design = EditorState::fresh().design.clone();
        design.material.refractive_index_override = Some(1.77);
        let metadata = DesignMetadata {
            designer: "Capps, Jerry".into(),
            shape: "Oval".into(),
            ..Default::default()
        };
        let names = names_of("my-oval.psdd", &design, &metadata, &[]);
        assert_eq!(names.title, "my-oval");
        assert_eq!(names.designer, "Capps, Jerry");
        assert_eq!(names.shape, "Oval");
        assert_eq!(names.ri, "1.770");

        design.meta.headers = vec!["Stone".into(), "by Jane Doe".into()];
        let names = names_of("my-oval.psdd", &design, &DesignMetadata::default(), &[]);
        assert_eq!(names.designer, "Jane Doe");
        assert_eq!(names.shape, "");
    }

    #[test]
    fn the_open_design_has_names_only_while_it_can_be_read() {
        // A thread of its own: the stashed state is per thread.
        let checked = std::thread::spawn(|| {
            assert_eq!(open_design_names(&[]), None);
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            auto_solve::stash_editor_state(&state);
            assert_eq!(
                open_design_names(&[]).map(|names| names.title),
                Some("Untitled design".to_string())
            );
            let held = state.borrow_mut();
            assert_eq!(open_design_names(&[]), None);
            drop(held);
        });
        assert!(checked.join().is_ok());
    }

    #[test]
    fn an_opened_design_file_shows_its_own_name_with_its_extension() {
        assert_eq!(
            design_label_for(
                Some("tutorial-design.asc"),
                Some(Path::new("C:/designs/tutorial-design.psdd"))
            ),
            "tutorial-design.psdd"
        );
    }

    #[test]
    fn a_remembered_file_of_another_design_is_never_shown() {
        assert_eq!(
            design_label_for(Some("catalog.asc"), Some(Path::new("/x/other.psdd"))),
            "catalog.asc"
        );
    }

    #[test]
    fn a_design_without_a_file_keeps_its_schedule_name_or_untitled() {
        assert_eq!(
            design_label_for(Some("stone.asc"), None),
            "stone.asc",
            "a catalog or converted design"
        );
        assert_eq!(design_label_for(None, None), "Untitled design");
        assert_eq!(
            design_label_for(None, Some(Path::new("/x/other.psdd"))),
            "Untitled design",
            "a new design is not named after the file the last one came from"
        );
    }
}
