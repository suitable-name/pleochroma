//! What a design that is not the designer's own file says about itself: the marker lines of its
//! headers, read into a [`RecoveryNotice`] and the sentence a cutter sees.

use pleochroma_cut_core::Design;
use pleochroma_formats::asc::{
    RECOVERED_MARKER, is_angle_table_marker, is_reconstruction_marker,
};

/// Puts the header that says `reason` in front of a design opened from something stored beside
/// its unreadable design file.
pub(super) fn mark_recovered(design: &mut Design, reason: &str) {
    let reason = reason.lines().collect::<Vec<_>>().join(" ");
    design
        .meta
        .headers
        .insert(0, format!("{RECOVERED_MARKER} -- {reason}"));
}

/// Whether a header says that the masts were derived, not authored.
pub(in crate::gui::editor) fn is_reconstructed(design: &Design) -> bool {
    design
        .meta
        .headers
        .iter()
        .any(|header| is_reconstruction_marker(header))
}

/// Why the open design is not the designer's own file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::editor) enum RecoveryNotice<'a> {
    /// The design file could not be read; `rebuilt`: not even a schedule was beside it.
    DamagedFile { cause: &'a str, rebuilt: bool },
    /// The design was rebuilt from its angle table.
    AngleTable,
    /// Any other marker: masts a solver calculated, or the stand-ins of a saved draft.
    DerivedMasts,
}

/// The notice the headers of `design` carry; `None` for a design that says nothing.
#[must_use]
pub(in crate::gui::editor) fn recovery_notice(design: &Design) -> Option<RecoveryNotice<'_>> {
    let headers = &design.meta.headers;
    let angle_table = headers.iter().any(|header| is_angle_table_marker(header));
    if let Some(rest) = headers
        .iter()
        .find_map(|header| header.strip_prefix(RECOVERED_MARKER))
    {
        return Some(RecoveryNotice::DamagedFile {
            cause: rest.strip_prefix(" -- ").unwrap_or_default().trim(),
            rebuilt: angle_table,
        });
    }
    if angle_table {
        return Some(RecoveryNotice::AngleTable);
    }
    is_reconstructed(design).then_some(RecoveryNotice::DerivedMasts)
}

impl RecoveryNotice<'_> {
    /// The notice in words, each sentence with its full stop.
    #[must_use]
    pub(in crate::gui::editor) fn sentence(self) -> String {
        match self {
            Self::DamagedFile { cause, rebuilt } => {
                let cause = cause.trim_end_matches('.');
                let failed = if cause.is_empty() {
                    "The design file could not be read.".to_owned()
                } else {
                    format!("The design file could not be read: {cause}.")
                };
                let opened = if rebuilt {
                    "The design was rebuilt from its angle table, which has no mast distances."
                } else {
                    "The design was opened from the cutting instructions stored beside it."
                };
                format!("{failed} {opened}")
            }
            Self::AngleTable => "This design was rebuilt from its angle table, which has no mast \
                 distances. Its facet depths are approximate."
                .to_owned(),
            Self::DerivedMasts => "The mast distances of this design do not come from an \
                 original file. Check them before you cut."
                .to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_core::PreformSpec;
    use pleochroma_formats::asc::{AscSchedule, mark_reconstructed};
    use pleochroma_vault::{
        local::{ReconstructInput, reconstruct_asc_schedule_checked},
        model::angle::AngleSetting,
    };

    use super::*;

    const ANGLE_TABLE: &str = "This design was rebuilt from its angle table, which has no mast \
         distances. Its facet depths are approximate.";
    const DERIVED: &str = "The mast distances of this design do not come from an original file. \
         Check them before you cut.";

    fn design_with(headers: Vec<String>) -> Design {
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.54);
        design.meta.headers = headers;
        design
    }

    /// The header lines `mark_reconstructed` writes for `note`.
    fn marked(note: &str) -> Vec<String> {
        let mut schedule = AscSchedule::default();
        mark_reconstructed(&mut schedule, note);
        schedule.headers
    }

    /// The header lines of a schedule rebuilt from an angle table.
    fn rebuilt_headers() -> Vec<String> {
        let rows = [AngleSetting {
            order_index: 0,
            facet: "T".to_owned(),
            angle: "0".to_owned(),
            index: "0, 24".to_owned(),
            ..AngleSetting::default()
        }];
        reconstruct_asc_schedule_checked(&ReconstructInput {
            title: "Checked",
            refractive_index: Some("1.76"),
            fallback_refractive_index: 1.54,
            index_gear: Some("96"),
            symmetry_order: Some("4"),
            mirror: Some(true),
            angle_settings: &rows,
        })
        .expect("the table reads")
        .expect("a row gives a schedule")
        .schedule
        .headers
    }

    /// A design, the notice its headers give and the sentence of that notice.
    type Case = (Design, Option<RecoveryNotice<'static>>, &'static str);

    fn recovered(headers: Vec<String>, reason: &str) -> Design {
        let mut design = design_with(headers);
        mark_recovered(&mut design, reason);
        design
    }

    /// The designs that are not marked, and those of a damaged design file.
    fn file_cases() -> Vec<Case> {
        vec![
            (design_with(Vec::new()), None, ""),
            (design_with(vec!["River Stone".to_owned()]), None, ""),
            (
                recovered(Vec::new(), "'a.psdd' could not be opened (bad)"),
                Some(RecoveryNotice::DamagedFile {
                    cause: "'a.psdd' could not be opened (bad)",
                    rebuilt: false,
                }),
                "The design file could not be read: 'a.psdd' could not be opened (bad). The \
                 design was opened from the cutting instructions stored beside it.",
            ),
            (
                recovered(rebuilt_headers(), "broken."),
                Some(RecoveryNotice::DamagedFile {
                    cause: "broken.",
                    rebuilt: true,
                }),
                "The design file could not be read: broken. The design was rebuilt from its \
                 angle table, which has no mast distances.",
            ),
            (
                design_with(vec![RECOVERED_MARKER.to_owned()]),
                Some(RecoveryNotice::DamagedFile {
                    cause: "",
                    rebuilt: false,
                }),
                "The design file could not be read. The design was opened from the cutting \
                 instructions stored beside it.",
            ),
        ]
    }

    /// The designs whose masts are derived.
    fn derived_cases() -> Vec<Case> {
        vec![
            (
                design_with(rebuilt_headers()),
                Some(RecoveryNotice::AngleTable),
                ANGLE_TABLE,
            ),
            (
                design_with(marked("angle-table reconstruction, no attached .asc")),
                Some(RecoveryNotice::AngleTable),
                ANGLE_TABLE,
            ),
            (
                design_with(marked("MeetPointSolver measured coverage 1/1")),
                Some(RecoveryNotice::DerivedMasts),
                DERIVED,
            ),
            (
                design_with(marked("no tiers yet")),
                Some(RecoveryNotice::DerivedMasts),
                DERIVED,
            ),
            (
                design_with(
                    std::iter::once("River Stone".to_owned())
                        .chain(marked("solved"))
                        .collect(),
                ),
                Some(RecoveryNotice::DerivedMasts),
                DERIVED,
            ),
        ]
    }

    #[test]
    fn each_marker_gives_its_own_sentence() {
        for (design, expected, sentence) in &[file_cases(), derived_cases()].concat() {
            let notice = recovery_notice(design);
            assert_eq!(notice, *expected, "{:?}", design.meta.headers);
            let said = notice.map_or_default(RecoveryNotice::sentence);
            assert_eq!(said, *sentence);
            if said.is_empty() {
                continue;
            }
            for word in ["RECONSTRUCTED", "--", "catalog", "CATALOG", ".."] {
                assert!(!said.contains(word), "{said}: {word}");
            }
            assert!(said.ends_with('.'), "{said}");
        }
    }
}
