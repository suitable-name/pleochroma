//! Which of a design's own files an export of the header saves as it is.

use pleochroma_vault::local::DesignFileKind;

/// Why a remote design without a stored `.asc` cannot be exported.
const NO_REMOTE_ASC: &str = "This remote design has no .asc file of its own. A new one can be \
                             made only from a design in the local library.";
/// Why a remote design without a stored `.gcs` cannot be exported.
const NO_REMOTE_GCS: &str = "This remote design has no .gcs file of its own. A new one can be \
                             made only from a design in the local library.";

/// The design's own file of `kind` among its attached files: the first one with that extension.
pub(super) fn stored<'a>(
    names: impl IntoIterator<Item = &'a str>,
    kind: DesignFileKind,
) -> Option<usize> {
    names
        .into_iter()
        .position(|name| DesignFileKind::from_file_name(name) == Some(kind))
}

/// Why the header cannot export `kind` for this design; "" when it can.
pub(in crate::gui::library) fn export_reason<'a>(
    names: impl IntoIterator<Item = &'a str>,
    kind: DesignFileKind,
    remote: bool,
) -> &'static str {
    if !remote || stored(names, kind).is_some() {
        return "";
    }
    match kind {
        DesignFileKind::Gcs => NO_REMOTE_GCS,
        DesignFileKind::Asc | DesignFileKind::Gem => NO_REMOTE_ASC,
    }
}

#[cfg(test)]
mod tests {
    use super::{NO_REMOTE_ASC, NO_REMOTE_GCS, export_reason, stored};
    use pleochroma_vault::local::DesignFileKind::{Asc, Gcs};

    #[test]
    fn the_design_files_decide_what_the_header_can_export() {
        assert_eq!(stored(["sheet.pdf", "Round.ASC"], Asc), Some(1));
        assert_eq!(stored(["sheet.pdf", "Round.ASC"], Gcs), None);
        // A design imported from a `.gcs` saves that file.
        assert_eq!(stored(["octabar.asc", "octabar.gcs"], Gcs), Some(1));
        assert_eq!(stored(["a.asc", "b.asc"], Asc), Some(0));
        assert_eq!(stored([".asc"], Asc), None);
        assert_eq!(stored([], Asc), None);

        for remote in [false, true] {
            assert_eq!(export_reason(["Round.ASC"], Asc, remote), "");
        }
        assert_eq!(export_reason(["round.gem"], Asc, false), "");
        assert_eq!(
            export_reason(["round.gem"], Asc, true),
            "This remote design has no .asc file of its own. A new one can be made only from a \
             design in the local library."
        );
        assert_eq!(export_reason(["round.gem"], Asc, true), NO_REMOTE_ASC);
        assert_eq!(export_reason(["round.gem"], Gcs, true), NO_REMOTE_GCS);
        assert!(NO_REMOTE_GCS.contains("no .gcs file of its own"));
    }
}
