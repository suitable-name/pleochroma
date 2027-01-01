//! [`AscTier`]: one `a` record -- a single facet tier at a given angle and
//! mast (height) setting, occurring at one or more index-wheel positions.

use super::meet_instruction::{MeetInstruction, parse_meet_instruction};
use crate::limits::in_range;

/// One `a` record: a single facet tier at a given angle and mast (height) setting,
/// occurring at one or more index-wheel positions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AscTier {
    /// Signed angle from the girdle plane, in degrees: negative is pavilion, positive is
    /// crown. A zero angle is a flat facet, and the SIGN of the zero records its side:
    /// a sign-negative zero (`-0.0`, [`f64::is_sign_negative`]) is the culet, a positive
    /// zero is the table.
    ///
    /// [`super::parse_asc`] folds both file spellings of the culet (a `0` angle with a
    /// negative distance, or a `-0.000000` token) into the sign-negative zero, so no
    /// consumer needs the file order to tell a culet from a table.
    pub angle_deg: f64,
    /// The "mast" / height setting: how far the facet plane is cut from the stone's
    /// center. [`super::parse_asc`] stores the magnitude: the culet's documented
    /// negative distance becomes a positive one (moving the sign onto
    /// [`Self::angle_deg`]'s zero), and a negative distance on any other tier is
    /// stored as its magnitude with a warning. A tier built by hand should use a
    /// non-negative value; [`super::to_asc_string`] writes the magnitude either way.
    pub mast: f64,
    /// Facet name(s) as written in the file (e.g. "P1", "C7", "G1", "1", "U"). Empty
    /// when the file leaves the facet unnamed. Several distinct names on one tier are
    /// joined with `/`, in first-seen order with consecutive repeats collapsed. This
    /// folded label is what tier-level consumers (meet resolution, cut-sheet labels)
    /// read; [`Self::index_names`] keeps the per-facet placement.
    ///
    /// Not public: `name` and `index_names` hold one fact, so outside this crate they are
    /// read through [`Self::name`] and [`Self::index_names`] and changed through
    /// [`Self::set_name`] and [`Self::set_index_names`], which keep them in agreement.
    pub(crate) name: String,
    /// Every index-wheel position at which this tier's facet occurs. Usually integers;
    /// fractional positions occur for angles that do not land on a gear tooth.
    pub indices: Vec<f64>,
    /// Every `n <name>` group in file order, as `(position, name)`. `position` indexes
    /// [`Self::indices`]: `GemCAD` binds a name to the index written just before it
    /// (position 0 for a name before any index), and its diagram labels that facet.
    /// Repeats are kept, since one tier can label two facets with the same name.
    ///
    /// [`super::to_asc_string`] writes names back at these positions. A tier built by
    /// hand (for example exported from the editor) has none, and the writer then puts
    /// [`Self::name`] after the first index, `GemCAD`'s default labelling.
    pub(crate) index_names: Vec<(usize, String)>,
    /// Free-text notes after the `G` marker, if any (e.g. "Cut to mast depth X.").
    pub notes: String,
}

/// Why [`AscTier::set_index_names`] refused a list of names.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AscTierError {
    /// The names do not fold into the tier's [`AscTier::name`] (in order, consecutive repeats
    /// collapsed, joined with `/`).
    NamesDoNotFoldIntoName,
    /// A position is smaller than the one before it. The `.asc` writer places names in
    /// index order, so such a list would be written in another order than the one checked.
    PositionsNotInOrder {
        /// The offending position.
        position: usize,
        /// The position listed before it.
        previous: usize,
    },
    /// A position lies past the tier's last index.
    PositionOutOfRange {
        /// The offending position.
        position: usize,
        /// How many indices the tier has.
        indices: usize,
    },
}

impl std::fmt::Display for AscTierError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NamesDoNotFoldIntoName => {
                f.write_str("the facet names do not fold into the tier's name")
            }
            Self::PositionsNotInOrder { position, previous } => write!(
                f,
                "facet name position {position} is listed after position {previous}; names must \
                 be listed in index order"
            ),
            Self::PositionOutOfRange { position, indices } => write!(
                f,
                "facet name position {position} is past the tier's {indices} indices"
            ),
        }
    }
}

impl std::error::Error for AscTierError {}

impl AscTier {
    /// A tier at `angle_deg` and `mast` named `name`, occurring at `indices`, with no
    /// per-index name placement and no notes. The writer puts `name` after the first index.
    #[must_use]
    pub fn new(angle_deg: f64, mast: f64, name: impl Into<String>, indices: Vec<f64>) -> Self {
        Self {
            angle_deg,
            mast,
            name: name.into(),
            indices,
            index_names: Vec::new(),
            notes: String::new(),
        }
    }

    /// This tier with `notes` as its free-text notes.
    #[must_use]
    pub fn with_notes(mut self, notes: impl Into<String>) -> Self {
        self.notes = notes.into();
        self
    }

    /// The folded facet name, see the field note on `name` in the struct docs: several
    /// names joined with `/`; empty when unnamed.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every `n <name>` group as `(position, name)`; see [`Self::set_index_names`].
    #[must_use]
    pub fn index_names(&self) -> &[(usize, String)] {
        &self.index_names
    }

    /// Renames the tier and drops the per-index placement, which described the old name:
    /// the writer then puts the new name after the first index.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
        self.index_names.clear();
    }

    /// Records where each facet name sits. The names must fold into [`Self::name`] (in
    /// order, consecutive repeats collapsed, joined with `/`), and every position must
    /// index one of [`Self::indices`] (position 0 is always allowed: a name before any
    /// index binds there). Positions must not decrease: that is the order the `.asc` writer
    /// emits them in, and names at one position keep the order given.
    ///
    /// # Errors
    ///
    /// [`AscTierError::PositionOutOfRange`] for a position past the last index,
    /// [`AscTierError::PositionsNotInOrder`] for a position below the one before it,
    /// [`AscTierError::NamesDoNotFoldIntoName`] when the fold differs from the tier's
    /// name; the tier is left unchanged.
    pub fn set_index_names(&mut self, names: Vec<(usize, String)>) -> Result<(), AscTierError> {
        if let Some(&(position, _)) = names
            .iter()
            .find(|(position, _)| *position > 0 && *position >= self.indices.len())
        {
            return Err(AscTierError::PositionOutOfRange {
                position,
                indices: self.indices.len(),
            });
        }
        if let Some(pair) = names.windows(2).find(|pair| pair[1].0 < pair[0].0) {
            return Err(AscTierError::PositionsNotInOrder {
                position: pair[1].0,
                previous: pair[0].0,
            });
        }
        // No placement at all is always consistent: the writer then uses `name` alone.
        if !names.is_empty() && !super::write::folds_to(&names, &self.name) {
            return Err(AscTierError::NamesDoNotFoldIntoName);
        }
        self.index_names = names;
        Ok(())
    }

    /// Every distinct name this tier is known by, split back out of the joined
    /// `name` field (see that field's doc comment for why more than one name folds
    /// into a single `/`-joined string). Empty if the tier is unnamed.
    ///
    /// `/` is the separator and is never escaped: a name that itself contains `/`
    /// (typed by hand, for instance) is indistinguishable from a group of names and
    /// is split into several here.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        if self.name.is_empty() {
            Vec::new()
        } else {
            self.name.split('/').collect()
        }
    }

    /// `true` for a zero-angle tier on the pavilion side (the culet): a
    /// sign-negative zero [`Self::angle_deg`]. See that field's doc comment.
    #[must_use]
    pub const fn is_culet(&self) -> bool {
        self.angle_deg == 0.0 && self.angle_deg.is_sign_negative()
    }

    /// Replaces every number of this tier that is not finite or is beyond 1e6 in magnitude
    /// by a usable one and returns the names of the fields it replaced (`"angle"`,
    /// `"mast"`, `"index"`): the angle and the mast by `0`, an index by `teeth` (tooth 0,
    /// as `.asc` writes it). The converters use it so the schedule they return always
    /// writes and parses back.
    pub(crate) fn replace_non_finite(&mut self, teeth: f64) -> Vec<&'static str> {
        let mut replaced = Vec::new();
        if !in_range(self.angle_deg) {
            self.angle_deg = 0.0;
            replaced.push("angle");
        }
        if !in_range(self.mast) {
            self.mast = 0.0;
            replaced.push("mast");
        }
        if self.indices.iter().any(|index| !in_range(*index)) {
            for index in &mut self.indices {
                if !in_range(*index) {
                    *index = teeth;
                }
            }
            replaced.push("index");
        }
        replaced
    }

    /// Parses `notes` (the raw text after this tier's `G` marker, if any) into a
    /// structured [`MeetInstruction`]. Returns `None` when there are no notes at all.
    ///
    /// Computed on demand from the raw notes, which [`super::to_asc_string`] writes back
    /// verbatim; no stored parse can drift from the text.
    #[must_use]
    pub fn meet_instruction(&self) -> Option<MeetInstruction> {
        parse_meet_instruction(&self.notes)
    }
}
