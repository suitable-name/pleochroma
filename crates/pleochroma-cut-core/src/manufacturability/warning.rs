//! [`ManufacturabilityWarning`], the one type every check reports through. See the parent
//! module's doc comment for the checks and why each is a warning.

use crate::design::TierId;
use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

/// One manufacturability problem found in a [`crate::design::Design`]. The mesh-based
/// variants need an already-solved design.
///
/// Always a warning for the user, never acted on by this crate: `History` is the sole
/// mutator of `Design`, and this module does not touch one.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ManufacturabilityWarning {
    /// Geometry reconstruction stopped before the manufacturability checks could finish.
    GeometryIncomplete {
        /// Why geometry could not be classified.
        reason: SolidIncompleteReason,
    },
    /// A facet plane this tier describes never reaches the solid's surface. Usually a
    /// later tier's cut removed it entirely; a facet outside the rough, or one whose
    /// material an earlier tier removed, is reported the same way. `vanished` counts how many
    /// of the tier's own facet-plane copies (its index-wheel orbit) are
    /// affected; `total` is how many that tier contributes in total (`1` for
    /// a tier with no listed indices).
    VanishingFacet {
        tier_index: usize,
        /// The stable id of the tier at `tier_index` when this warning was built
        /// (the tier table badges rows directly instead of parsing 'tier N' out
        /// of the message). See [`Self::tier_id`].
        tier_id: TierId,
        tier_name: String,
        vanished: usize,
        total: usize,
    },
    /// A facet survives (it has a real polygon on the solid's surface) but
    /// that polygon is too small -- its area falls under the configured threshold, or it
    /// is so narrow that a square as wide as the facet would -- see
    /// [`super::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2`]. `facet_plane_index` is the
    /// index into [`crate::design::Design::planes`]'s combined list, for a caller that
    /// wants to highlight the exact facet (e.g. via
    /// [`pleochroma::geometry::stone_metrics::SolidMesh::rings`]). `area` is the
    /// polygon's area, or for a narrow facet the area of the square its width allows;
    /// `area` and
    /// `threshold` stay in the design's own arbitrary "mast unit" scale (never
    /// meaningful to a cutter on their own -- see [`Self`]'s `Display` impl,
    /// which reports both as a fraction of `width_axis` instead).
    UndersizedFacet {
        tier_index: usize,
        /// See [`Self::VanishingFacet`]'s own `tier_id` doc comment.
        tier_id: TierId,
        tier_name: String,
        facet_plane_index: usize,
        area: f64,
        threshold: f64,
        /// The solid's own measured width (the smaller of its two horizontal extents), in
        /// the same "mast unit" scale as `area`/`threshold` -- lets [`Self`]'s `Display`
        /// impl report the facet's size as a cutter-meaningful percentage of
        /// stone width (`sqrt(area) / width_axis`) instead of a raw area no
        /// design-independent number could ever be compared against.
        width_axis: f64,
    },
    /// One of this tier's authored index-wheel positions does not land on a
    /// real gear tooth. The check leaves the authored index unchanged.
    FractionalIndex {
        tier_index: usize,
        /// See [`Self::VanishingFacet`]'s own `tier_id` doc comment.
        tier_id: TierId,
        tier_name: String,
        requested: f64,
        /// Nearest real tooth in `0..gear`, or NaN for a non-finite index.
        achievable: f64,
        /// Signed local error from the unwrapped nearest tooth to the requested
        /// position, in degrees. NaN for a non-finite index.
        azimuth_error_deg: f64,
    },
    /// This tier's [`pleochroma::geometry::meet_solver::MeetConstraint::MeetNamed`] resolves
    /// (see [`pleochroma::geometry::meet_solver::MeetNameResolver`]) to a target at or after
    /// this tier in the schedule. The solve is valid, since the solver ignores file order,
    /// but the target facet does not exist yet when this tier is cut.
    OutOfOrderMeet {
        tier_index: usize,
        /// See [`Self::VanishingFacet`]'s own `tier_id` doc comment.
        tier_id: TierId,
        tier_name: String,
        target_tier_index: usize,
        target_tier_name: String,
    },
    /// This tier's [`pleochroma::geometry::meet_solver::MeetConstraint::MeetNamed`] names at
    /// least one target that [`crate::design::meet_name_is_asc_safe`] rejects. Such a name
    /// would not re-parse to itself from a plain `.asc` `"Meet <names>"` export (see that
    /// function's doc for the rules). `unsafe_names` lists the failures in authored order.
    MeetNameNotAscSafe {
        tier_index: usize,
        /// See [`Self::VanishingFacet`]'s own `tier_id` doc comment.
        tier_id: TierId,
        tier_name: String,
        unsafe_names: Vec<String>,
    },
    /// A concave tool removes nothing: its volume lies outside the stone (or only
    /// grazes it, or the part inside it has no volume), so the tier cuts no facet there. `tier` indexes
    /// [`crate::design::Design::concave_tiers`] and `placement` that tier's
    /// `indices`; both concave variants below use the same pair.
    ToolMissesStone { tier: usize, placement: usize },
    /// A concave tool cuts clean through the stone: it reaches two flat facets
    /// facing opposite ways, leaving a hole rather than a facet. `facet` is the
    /// lowest-numbered of the touching facets that has such an opposite, as an
    /// index into [`crate::design::Design::planes`]'s combined list. A
    /// reciprocating tool's stroke ends do not count (they leave through the
    /// facets at either end of its axis by design).
    ToolBreaksThrough {
        tier: usize,
        placement: usize,
        facet: usize,
    },
    /// A concave tool cuts away a vertex where three or more of the schedule's flat
    /// facets meet (`vertex` indexes the flat stone's deduplicated vertex list), so
    /// the meet point those facets were cut to no longer exists.
    ToolRemovesMeet {
        tier: usize,
        placement: usize,
        vertex: usize,
    },
    /// Two concave tools remove overlapping volume from the stone. `a` and `b` are
    /// positions in [`crate::design::Design::concave_tools_from_solved`]'s output
    /// (`a < b`), not tier indices; the placement list maps them back.
    ToolsOverlap { a: usize, b: usize },
    /// A facet survives the concave cuts but is a sliver: a flat facet whose area
    /// the tools reduce below the minimum, or a tool surface that small. `facet` is
    /// an index into the flat planes followed by the tools (a tool's facet id is
    /// `planes.len() + k`), the numbering `build_solid_mesh_geom` uses.
    ConcaveSliver { facet: usize },
    /// The concave tools shrink the stone's width, length or height: the finished stone is
    /// smaller than the flat schedule implies on that side, and this tool cuts away a vertex
    /// at that extreme. A tool that takes a vertex which another vertex or a face still backs
    /// does not raise it.
    ToolRemovesHullVertex { tier: usize, placement: usize },
    /// A concave tool sits wholly inside the stone: it removes volume but never reaches
    /// a flat facet, so it would be an internal void, which no cutter can reach. The
    /// tool's position or size is wrong (a displacement or depth beyond the stone, or a
    /// tool too small for the depth asked of it).
    ToolEnclosed { tier: usize, placement: usize },
    /// The design has concave tiers and the file format being written (`.asc`,
    /// `.gem`, `.gcs`) cannot represent them, so they are left out of the tier
    /// records (`.asc` keeps two footnotes per tier; the native `.psdd` file
    /// stays the lossless carrier). About the design as a whole, so it names no
    /// tier: [`Self::tier_index`] reports `0` and [`Self::tier_id`] `TierId(0)` for
    /// it, and it belongs to the export notice, never to a tier-table row.
    ConcaveTiersOmittedFromExport {
        /// How many concave tiers are left out.
        count: usize,
    },
}

impl ManufacturabilityWarning {
    /// The reason a geometry check could not finish, when this warning reports a refusal.
    #[must_use]
    pub const fn incomplete_geometry_reason(&self) -> Option<SolidIncompleteReason> {
        match self {
            Self::GeometryIncomplete { reason } => Some(*reason),
            _ => None,
        }
    }

    /// The flat tier this warning is about, so a caller such as the editor's tier table can
    /// attribute it to a row. Concave-tool and export warnings report `0`; see
    /// [`Self::concave_tier`].
    #[must_use]
    pub const fn tier_index(&self) -> usize {
        match self {
            Self::VanishingFacet { tier_index, .. }
            | Self::UndersizedFacet { tier_index, .. }
            | Self::FractionalIndex { tier_index, .. }
            | Self::OutOfOrderMeet { tier_index, .. }
            | Self::MeetNameNotAscSafe { tier_index, .. } => *tier_index,
            Self::GeometryIncomplete { .. }
            | Self::ConcaveTiersOmittedFromExport { .. }
            | Self::ToolMissesStone { .. }
            | Self::ToolBreaksThrough { .. }
            | Self::ToolRemovesMeet { .. }
            | Self::ToolsOverlap { .. }
            | Self::ConcaveSliver { .. }
            | Self::ToolRemovesHullVertex { .. }
            | Self::ToolEnclosed { .. } => 0,
        }
    }

    /// The stable [`TierId`] of the flat tier this warning is about, as of the solve it was
    /// built from. Unlike a position, it survives add, remove, move and undo, so a row can be
    /// badged by id. Concave-tool and export warnings report `TierId(0)`.
    #[must_use]
    pub const fn tier_id(&self) -> TierId {
        match self {
            Self::VanishingFacet { tier_id, .. }
            | Self::UndersizedFacet { tier_id, .. }
            | Self::FractionalIndex { tier_id, .. }
            | Self::OutOfOrderMeet { tier_id, .. }
            | Self::MeetNameNotAscSafe { tier_id, .. } => *tier_id,
            Self::GeometryIncomplete { .. }
            | Self::ConcaveTiersOmittedFromExport { .. }
            | Self::ToolMissesStone { .. }
            | Self::ToolBreaksThrough { .. }
            | Self::ToolRemovesMeet { .. }
            | Self::ToolsOverlap { .. }
            | Self::ConcaveSliver { .. }
            | Self::ToolRemovesHullVertex { .. }
            | Self::ToolEnclosed { .. } => TierId(0),
        }
    }

    /// The concave tier (index into [`crate::design::Design::concave_tiers`]) this
    /// warning is about, for the variants that name one. [`Self::tier_index`] and
    /// [`Self::tier_id`] are about flat tiers and report `0` for these, so a
    /// tier-table row never inherits a concave tool's warning by accident.
    #[must_use]
    pub const fn concave_tier(&self) -> Option<usize> {
        match self {
            Self::ToolMissesStone { tier, .. }
            | Self::ToolBreaksThrough { tier, .. }
            | Self::ToolRemovesMeet { tier, .. }
            | Self::ToolRemovesHullVertex { tier, .. }
            | Self::ToolEnclosed { tier, .. } => Some(*tier),
            Self::VanishingFacet { .. }
            | Self::UndersizedFacet { .. }
            | Self::FractionalIndex { .. }
            | Self::OutOfOrderMeet { .. }
            | Self::MeetNameNotAscSafe { .. }
            | Self::GeometryIncomplete { .. }
            | Self::ConcaveTiersOmittedFromExport { .. }
            | Self::ToolsOverlap { .. }
            | Self::ConcaveSliver { .. } => None,
        }
    }

    /// How many real facets this warning counts as problem facets: the `vanished` facets of a
    /// [`Self::VanishingFacet`] (one finding covers a whole tier's orbit), `1` for an
    /// [`Self::UndersizedFacet`], `0` for every other variant. The Baseline strip's "Problem
    /// Facets" figure, the sweep's `problem_facets` column and the status strip's "(M facets)"
    /// all sum this.
    #[must_use]
    pub const fn problem_facets(&self) -> usize {
        match self {
            Self::VanishingFacet { vanished, .. } => *vanished,
            Self::UndersizedFacet { .. } => 1,
            Self::FractionalIndex { .. }
            | Self::OutOfOrderMeet { .. }
            | Self::MeetNameNotAscSafe { .. }
            | Self::GeometryIncomplete { .. }
            | Self::ConcaveTiersOmittedFromExport { .. }
            | Self::ToolMissesStone { .. }
            | Self::ToolBreaksThrough { .. }
            | Self::ToolRemovesMeet { .. }
            | Self::ToolsOverlap { .. }
            | Self::ConcaveSliver { .. }
            | Self::ToolRemovesHullVertex { .. }
            | Self::ToolEnclosed { .. } => 0,
        }
    }

    /// The facet-plane index a caller should highlight in the 3D view, when this
    /// warning names one -- [`Self::UndersizedFacet`] and [`Self::ToolBreaksThrough`] do;
    /// every other variant is about a tier as a whole (a vanished facet has no surviving
    /// polygon left to highlight, and the index/cut-order checks are about
    /// authored state, not a specific facet).
    #[must_use]
    pub const fn facet_plane_index(&self) -> Option<usize> {
        match self {
            Self::UndersizedFacet {
                facet_plane_index, ..
            }
            | Self::ToolBreaksThrough {
                facet: facet_plane_index,
                ..
            } => Some(*facet_plane_index),
            Self::VanishingFacet { .. }
            | Self::FractionalIndex { .. }
            | Self::OutOfOrderMeet { .. }
            | Self::MeetNameNotAscSafe { .. }
            | Self::GeometryIncomplete { .. }
            | Self::ConcaveTiersOmittedFromExport { .. }
            | Self::ToolMissesStone { .. }
            | Self::ToolRemovesMeet { .. }
            | Self::ToolsOverlap { .. }
            | Self::ConcaveSliver { .. }
            | Self::ToolRemovesHullVertex { .. }
            | Self::ToolEnclosed { .. } => None,
        }
    }
}

impl std::fmt::Display for ManufacturabilityWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VanishingFacet { .. }
            | Self::UndersizedFacet { .. }
            | Self::FractionalIndex { .. }
            | Self::OutOfOrderMeet { .. }
            | Self::MeetNameNotAscSafe { .. } => self.fmt_flat(f),
            _ => self.fmt_tools(f),
        }
    }
}

impl ManufacturabilityWarning {
    /// The flat-tier warnings: one sentence per variant, with tier numbers counted from 1.
    fn fmt_flat(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Tier numbers in these strings are 1-based, as the tier table shows them. The
        // fields and `Self::tier_index` stay 0-based, since they index `Design::tiers`.
        match self {
            Self::VanishingFacet {
                tier_index,
                tier_name,
                vanished,
                total,
                ..
            } => write!(
                f,
                "tier {} ({tier_name}): {vanished}/{total} facet(s) do not reach the \
                 stone's surface",
                tier_index + 1
            ),
            Self::UndersizedFacet {
                tier_index,
                tier_name,
                area,
                threshold,
                width_axis,
                ..
            } => {
                // Shown as a percentage of stone width (`sqrt(area) / width_axis`), since a raw
                // design-scale area means nothing to a cutter.
                let facet_pct = if *width_axis > 0.0 {
                    100.0 * area.sqrt() / width_axis
                } else {
                    f64::NAN
                };
                let threshold_pct = if *width_axis > 0.0 {
                    100.0 * threshold.sqrt() / width_axis
                } else {
                    f64::NAN
                };
                write!(
                    f,
                    "tier {} ({tier_name}): facet is only the size of a square {facet_pct:.2}% of \
                     the stone's width across, below the {threshold_pct:.2}% minimum",
                    tier_index + 1
                )
            }
            Self::FractionalIndex {
                tier_index,
                tier_name,
                requested,
                achievable,
                azimuth_error_deg,
                ..
            } => {
                if !requested.is_finite() || !achievable.is_finite() {
                    return write!(
                        f,
                        "tier {} ({tier_name}): an index position is not a number",
                        tier_index + 1
                    );
                }
                write!(
                    f,
                    "tier {} ({tier_name}): index {requested} does not land on a gear \
                     tooth; nearest achievable is {achievable} ({azimuth_error_deg:+.4} deg azimuth \
                     error)",
                    tier_index + 1
                )
            }
            Self::OutOfOrderMeet {
                tier_index,
                tier_name,
                target_tier_index,
                target_tier_name,
                ..
            } => write!(
                f,
                "tier {} ({tier_name}): meets tier {} \
                 ({target_tier_name}), which is cut later",
                tier_index + 1,
                target_tier_index + 1
            ),
            Self::MeetNameNotAscSafe {
                tier_index,
                tier_name,
                unsafe_names,
                ..
            } => write!(
                f,
                "tier {} ({tier_name}): meet target name(s) {} would not survive a plain \
                 .asc export/re-import -- rename without spaces, commas or semicolons, and \
                 without leading/trailing punctuation",
                tier_index + 1,
                unsafe_names.join(", ")
            ),
            _ => unreachable!("fmt sends only flat-tier warnings to fmt_flat"),
        }
    }

    /// The concave-tool and export warnings: one sentence per variant.
    fn fmt_tools(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolMissesStone { tier, placement } => write!(
                f,
                "concave tier {} placement {}: the tool removes nothing from the stone (it lies \
                 outside it or only grazes it)",
                tier + 1,
                placement + 1
            ),
            // The facet, vertex, tool and sliver numbers of these variants index internal lists
            // (the combined plane list, the stone's vertices, the expanded tool list), which no
            // table or view shows, so the texts name the tier and placement where there is one
            // and leave the internal number out.
            Self::ToolBreaksThrough {
                tier, placement, ..
            } => write!(
                f,
                "concave tier {} placement {}: the tool cuts clean through the stone \
                 (it reaches a facet and the facet opposite it)",
                tier + 1,
                placement + 1,
            ),
            Self::ToolRemovesMeet {
                tier, placement, ..
            } => write!(
                f,
                "concave tier {} placement {}: the tool cuts away a point where three or more \
                 facets meet",
                tier + 1,
                placement + 1,
            ),
            Self::ToolsOverlap { .. } => {
                write!(f, "two concave tools remove overlapping volume")
            }
            Self::ConcaveSliver { .. } => {
                write!(
                    f,
                    "the concave cuts leave a facet or a tool surface as a sliver"
                )
            }
            Self::ToolRemovesHullVertex { tier, placement } => write!(
                f,
                "concave tier {} placement {}: the tool cuts away a vertex that sets the \
                 stone's width, length or height",
                tier + 1,
                placement + 1
            ),
            Self::ToolEnclosed { tier, placement } => write!(
                f,
                "concave tier {} placement {}: the tool sits entirely inside the stone and never \
                 reaches its surface, so it cannot be cut",
                tier + 1,
                placement + 1
            ),
            Self::GeometryIncomplete { reason } => {
                write!(
                    f,
                    "manufacturability geometry checks did not finish ({reason})"
                )
            }
            Self::ConcaveTiersOmittedFromExport { count } => write!(
                f,
                "{count} concave tier(s) cannot be written to this format and are left out of \
                 its tiers; the .asc keeps them as footnotes, the .psdd file keeps \
                 them in full"
            ),
            _ => unreachable!("fmt sends only tool and export warnings to fmt_tools"),
        }
    }
}
