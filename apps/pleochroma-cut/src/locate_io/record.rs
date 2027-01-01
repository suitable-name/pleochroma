//! A located inclusion as the session remembers it: its marks, the rig it was located with, as
//! it was then, and the alignment, so that it can be solved again, for example after the rig
//! was calibrated anew.
//!
//! Records live as long as the window's session; a saved plan keeps only the inclusion's mesh.

use pleochroma_cut_core::rough_plan::{
    locate::{RigProfile, Rigid},
    shape::hull::ScanLineage,
};

use super::marks::MarkSet;

/// One inclusion that was located from photos and added to the rough.
#[derive(Debug, Clone, PartialEq)]
pub struct LocatedRecord {
    /// The rig it was located with, as it was then.
    pub rig: RigProfile,
    /// The marks, as fractions of the pictures.
    pub marks: MarkSet,
    /// The mesh-to-rig alignment used.
    pub alignment: Rigid,
    /// The scan and scale the alignment was fitted to.
    pub scan: ScanLineage,
    /// The located position in the rough's frame, in mm.
    pub position_mm: [f64; 3],
    /// The radius of the shell that was added, in mm.
    pub radius_mm: f64,
    /// The margin that was added, in mm.
    pub margin_mm: f64,
    /// The residual RMS of the rays when it was located, in mm (how well the rays agree; not the
    /// position uncertainty, which near-parallel rays leave large with a residual of zero).
    pub rms_mm: f64,
}

impl LocatedRecord {
    /// The line the session list shows. `number` is the 1-based position in the list.
    #[must_use]
    pub fn row_text(&self, number: usize) -> String {
        let [x, y, z] = self.position_mm;
        format!(
            "{number}. ({x:.2}, {y:.2}, {z:.2}) mm, radius {:.2} mm, margin {:.2} mm, {} views, rig {}",
            self.radius_mm,
            self.margin_mm,
            self.marks.marked_views(),
            self.rig.name
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locate_io::marks::MarkLayer;

    fn record() -> LocatedRecord {
        let mut marks = MarkSet::new(3);
        for view in [0, 2] {
            marks.click(view, MarkLayer::Inclusion, [10.0, 20.0]);
        }
        LocatedRecord {
            rig: RigProfile::new("Bench", Vec::new(), 1.5),
            marks,
            alignment: Rigid::IDENTITY,
            scan: ScanLineage {
                scan: 7,
                scale: 1.0,
            },
            position_mm: [1.0, 2.5, 3.0],
            radius_mm: 0.5,
            margin_mm: 0.3,
            rms_mm: 0.05,
        }
    }

    #[test]
    fn the_row_names_the_place_the_size_the_views_and_the_rig() {
        assert_eq!(
            record().row_text(2),
            "2. (1.00, 2.50, 3.00) mm, radius 0.50 mm, margin 0.30 mm, 2 views, rig Bench"
        );
    }

    /// Fails if the session record, or the marks it keeps, get a storage format again.
    #[test]
    fn a_record_has_no_storage_format() {
        let word = concat!("ser", "de");
        assert!(!include_str!("record.rs").contains(word));
        assert!(!include_str!("marks.rs").contains(word));
    }
}
