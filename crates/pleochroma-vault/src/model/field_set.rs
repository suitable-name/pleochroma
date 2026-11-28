//! A small set of the catalogue fields a re-import has to treat on their own: see [`FieldSet`].

use serde::{Deserialize, Serialize};

/// A set of catalogue fields, one bit each.
///
/// The library keeps two of them per design (`diagram_entries.hand_edits` and
/// `diagram_entries.file_fields`): the fields the owner edited by hand, and the fields the file
/// last imported for the design supplied. `crate::local::reconcile_import` reads them when the
/// same design is imported again. A set is a plain number, so it is stored in one `INTEGER`
/// column and in the serde form of a record as a number; the empty set is `0` and the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FieldSet(u32);

impl FieldSet {
    /// The set with no field.
    pub const EMPTY: Self = Self(0);

    /// The title of the entry (`diagram_entries.title`).
    pub const TITLE: Self = Self(1 << 0);
    /// `designer_info`.
    pub const DESIGNER_INFO: Self = Self(1 << 1);
    /// `shape`.
    pub const SHAPE: Self = Self(1 << 2);
    /// `refractive_index`.
    pub const REFRACTIVE_INDEX: Self = Self(1 << 3);
    /// `index_gear`.
    pub const INDEX_GEAR: Self = Self(1 << 4);
    /// `facets_count`.
    pub const FACETS_COUNT: Self = Self(1 << 5);
    /// `symmetry_order`.
    pub const SYMMETRY_ORDER: Self = Self(1 << 6);
    /// `mirror_symmetry`.
    pub const MIRROR_SYMMETRY: Self = Self(1 << 7);
    /// `lw_ratio`.
    pub const LW_RATIO: Self = Self(1 << 8);
    /// `hw_ratio`.
    pub const HW_RATIO: Self = Self(1 << 9);
    /// `cw_ratio`.
    pub const CW_RATIO: Self = Self(1 << 10);
    /// `pw_ratio`.
    pub const PW_RATIO: Self = Self(1 << 11);
    /// `volume`.
    pub const VOLUME: Self = Self(1 << 12);

    /// `page_url`.
    pub const PAGE_URL: Self = Self(1 << 13);
    /// The diagram image: its name and its bytes together.
    pub const DIAGRAM_IMAGE: Self = Self(1 << 14);
    /// `competition_diagram`.
    pub const COMPETITION_DIAGRAM: Self = Self(1 << 15);
    /// `tw_ratio`.
    pub const TW_RATIO: Self = Self(1 << 16);
    /// `uw_ratio`.
    pub const UW_RATIO: Self = Self(1 << 17);
    /// `designer`.
    pub const DESIGNER: Self = Self(1 << 18);
    /// `source_citation`.
    pub const SOURCE_CITATION: Self = Self(1 << 19);
    /// `pdf_file`.
    pub const PDF_FILE: Self = Self(1 << 20);
    /// `gem_file`.
    pub const GEM_FILE: Self = Self(1 << 21);
    /// `shape_category`.
    pub const SHAPE_CATEGORY: Self = Self(1 << 22);

    /// Every field named above.
    pub const ALL: Self = Self((1 << 23) - 1);

    /// The set a stored number stands for; a number outside the `u32` range is the empty set.
    #[must_use]
    pub fn from_stored(value: i64) -> Self {
        u32::try_from(value).map_or(Self::EMPTY, Self)
    }

    /// The number the set is stored as.
    #[must_use]
    pub fn to_stored(self) -> i64 {
        i64::from(self.0)
    }

    /// Whether the set has no field.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every field of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// This set with the fields of `other` added.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Adds the fields of `other`.
    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Adds `other` when `condition` holds.
    pub const fn insert_if(&mut self, condition: bool, other: Self) {
        if condition {
            self.0 |= other.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_holds_the_fields_added_to_it_and_no_other() {
        let mut set = FieldSet::default();
        assert!(set.is_empty());
        set.insert(FieldSet::TITLE);
        set.insert_if(false, FieldSet::SHAPE);
        set.insert_if(true, FieldSet::VOLUME);
        assert!(set.contains(FieldSet::TITLE));
        assert!(set.contains(FieldSet::VOLUME));
        assert!(!set.contains(FieldSet::SHAPE));
        assert!(set.contains(FieldSet::TITLE.with(FieldSet::VOLUME)));
        assert!(!set.contains(FieldSet::TITLE.with(FieldSet::SHAPE)));
        assert!(FieldSet::ALL.contains(set));
    }

    #[test]
    fn the_stored_form_round_trips_and_an_impossible_number_is_the_empty_set() {
        let set = FieldSet::TITLE.with(FieldSet::SHAPE_CATEGORY);
        assert_eq!(FieldSet::from_stored(set.to_stored()), set);
        assert_eq!(FieldSet::from_stored(-1), FieldSet::EMPTY);
        assert_eq!(FieldSet::from_stored(i64::MAX), FieldSet::EMPTY);
        assert_eq!(FieldSet::from_stored(0), FieldSet::default());
    }

    #[test]
    fn the_serde_form_is_a_plain_number() {
        let set = FieldSet::TITLE.with(FieldSet::DESIGNER);
        let text = serde_json::to_string(&set).unwrap();
        assert_eq!(text, set.to_stored().to_string());
        assert_eq!(serde_json::from_str::<FieldSet>(&text).unwrap(), set);
    }

    #[test]
    fn every_constant_is_a_distinct_single_field() {
        let all = [
            FieldSet::TITLE,
            FieldSet::DESIGNER_INFO,
            FieldSet::SHAPE,
            FieldSet::REFRACTIVE_INDEX,
            FieldSet::INDEX_GEAR,
            FieldSet::FACETS_COUNT,
            FieldSet::SYMMETRY_ORDER,
            FieldSet::MIRROR_SYMMETRY,
            FieldSet::LW_RATIO,
            FieldSet::HW_RATIO,
            FieldSet::CW_RATIO,
            FieldSet::PW_RATIO,
            FieldSet::VOLUME,
            FieldSet::PAGE_URL,
            FieldSet::DIAGRAM_IMAGE,
            FieldSet::COMPETITION_DIAGRAM,
            FieldSet::TW_RATIO,
            FieldSet::UW_RATIO,
            FieldSet::DESIGNER,
            FieldSet::SOURCE_CITATION,
            FieldSet::PDF_FILE,
            FieldSet::GEM_FILE,
            FieldSet::SHAPE_CATEGORY,
        ];
        let mut union = FieldSet::EMPTY;
        for field in all {
            assert_eq!(field.to_stored().count_ones(), 1);
            assert!(!union.contains(field), "{field:?} repeats");
            union.insert(field);
        }
        assert_eq!(union, FieldSet::ALL);
    }
}
