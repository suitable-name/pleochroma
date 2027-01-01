//! [`EditError`] and [`EditRefusal`], the way applying an edit can fail.

/// The cause of an [`EditError`]: set by its constructors and by the places that know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum EditRefusal {
    /// The named tier position is outside the tier list.
    #[default]
    OutOfRange,
    /// The edit's value for the named tier cannot be held: a number that is not finite, or a
    /// target that is not usable.
    InvalidValue,
    /// The edit gives a flat tier the name of a concave tier, or the other way round.
    NameClash,
    /// A concave tier would be invalid: its indices do not fit the gear, or it repeats a tooth.
    /// The position and the count are those of the concave list.
    ConcaveTier,
    /// A replacement schedule does not hold together: its ids, annotations or relations do not
    /// match its tiers.
    InconsistentSchedule,
    /// The edit concerns the whole design and names no tier: a number that is not finite or a
    /// preform with an unusable size.
    WholeDesign,
    /// The index gear or the symmetry order is not usable: each must be between 1 and
    /// the largest gear the file formats take.
    InvalidGear,
    /// A gear remap names a starting gear other than the design's own.
    RemapMismatch,
    /// The named concave tier position is outside the concave tier list. The position and the
    /// count are those of the concave list.
    ConcaveOutOfRange,
    /// The tier has no facet at the named index-wheel position.
    PositionNotInTier,
    /// The tier's angle follows a relation, so the edit cannot set it. The detail carries the
    /// relation's own sentence.
    FollowsRelation,
    /// The relations cannot be satisfied after the edit, or the relation asked for is not
    /// usable. The detail carries the relation's own sentence.
    RelationUnsatisfied,
    /// The edit would switch the last tier of a block that is pinned to a depth over to a meet,
    /// which leaves the block without a fixed depth and the design without a solve
    /// ([`crate::design::MissingAnchor`]). The detail carries the sentence for the cutter.
    LastFixedDepth,
}

/// Why an [`Edit`](super::Edit) could not be applied.
///
/// Often a position out of range for the design's current tier list ([`EditError::at`]). A
/// refusal that names no tier reuses this shape with `index: 0` ([`EditError::whole_design`]);
/// [`EditError::reason`] says which of the causes it is, among them a tier whose angle follows
/// a relation and relations that cannot be satisfied after the edit. Its `Display` says a
/// sentence of its own for each cause, and carries [`EditError::detail`] where there is one.
/// The constructors are the way to build one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditError {
    /// Tier position this refers to.
    pub index: usize,
    /// Number of tiers the design had when the edit was rejected.
    pub tier_count: usize,
    /// The cause of the refusal.
    pub reason: EditRefusal,
    /// What the check that refused the edit said, when it has more to say than the cause: the
    /// rule of the concave tier that was broken, or the sentence of the relation refusal.
    pub detail: Option<String>,
}

impl EditError {
    /// The refusal of an edit that names tier position `index` in a design of `tier_count`
    /// tiers because the position is out of range ([`EditRefusal::OutOfRange`]); give another
    /// cause with [`Self::because`].
    #[must_use]
    pub const fn at(index: usize, tier_count: usize) -> Self {
        Self {
            index,
            tier_count,
            reason: EditRefusal::OutOfRange,
            detail: None,
        }
    }

    /// The refusal of an edit that names concave tier position `index` in a design of
    /// `concave_count` concave tiers because the position is out of range
    /// ([`EditRefusal::ConcaveOutOfRange`]).
    #[must_use]
    pub const fn concave_at(index: usize, concave_count: usize) -> Self {
        Self {
            index,
            tier_count: concave_count,
            reason: EditRefusal::ConcaveOutOfRange,
            detail: None,
        }
    }

    /// The refusal of an edit that concerns the whole design and names no tier (a schedule
    /// with no gear, a number that is not finite): reported at position 0
    /// ([`EditRefusal::WholeDesign`]).
    #[must_use]
    pub const fn whole_design(tier_count: usize) -> Self {
        Self {
            index: 0,
            tier_count,
            reason: EditRefusal::WholeDesign,
            detail: None,
        }
    }

    /// This refusal with the cause `reason`.
    #[must_use]
    pub const fn because(mut self, reason: EditRefusal) -> Self {
        self.reason = reason;
        self
    }

    /// This refusal with `detail` as what the refusing check said.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (index, count) = (self.index, self.tier_count);
        match self.reason {
            EditRefusal::OutOfRange => write!(
                f,
                "tier index {index} out of range (the design has {count} tier(s))"
            ),
            EditRefusal::InvalidValue => {
                write!(f, "the value given for tier {index} cannot be used")
            }
            EditRefusal::NameClash => {
                write!(
                    f,
                    "the name of tier {index} clashes with a tier of the other kind"
                )
            }
            EditRefusal::ConcaveTier => {
                write!(
                    f,
                    "concave tier {index} would not be valid (the design has {count} concave tier(s))"
                )?;
                self.detail
                    .as_ref()
                    .map_or(Ok(()), |detail| write!(f, ": {detail}"))
            }
            EditRefusal::ConcaveOutOfRange => write!(
                f,
                "concave tier index {index} out of range (the design has {count} concave tier(s))"
            ),
            EditRefusal::PositionNotInTier => {
                write!(f, "tier {index} has no facet at that index-wheel position")
            }
            EditRefusal::FollowsRelation => {
                // The relation's own sentence stands alone; without one the cause is named.
                if let Some(detail) = &self.detail {
                    return f.write_str(detail);
                }
                write!(
                    f,
                    "the angle of tier {index} follows a relation, so the edit cannot set it"
                )
            }
            EditRefusal::RelationUnsatisfied => {
                if let Some(detail) = &self.detail {
                    return f.write_str(detail);
                }
                write!(
                    f,
                    "the relations between the tiers cannot be satisfied after this edit"
                )
            }
            EditRefusal::LastFixedDepth => {
                if let Some(detail) = &self.detail {
                    return f.write_str(detail);
                }
                write!(
                    f,
                    "tier {index} is the only fixed depth of its block, so it stays pinned"
                )
            }
            EditRefusal::InvalidGear => write!(
                f,
                "the index gear and the symmetry order must each be between 1 and the largest \
                 gear the file formats take"
            ),
            EditRefusal::RemapMismatch => write!(
                f,
                "the remap starts from a gear other than the design's own"
            ),
            EditRefusal::InconsistentSchedule => write!(
                f,
                "the replacement design does not hold together (refused at position {index})"
            ),
            EditRefusal::WholeDesign => {
                // A refusal that carries its own sentence (the identity
                // capacity check) shows that sentence, as the relation refusals do.
                if let Some(detail) = &self.detail {
                    return f.write_str(detail);
                }
                write!(
                    f,
                    "the edit cannot be applied to this design ({count} tier(s))"
                )
            }
        }
    }
}

impl std::error::Error for EditError {}
