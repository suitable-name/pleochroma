//! Surface finish of tiers and facets: how well each facet is polished, or how coarsely it is
//! ground, as authored in the design.
//!
//! # Where it lives
//!
//! A [`TierSurface`] sits in [`Design::tier_surfaces`], keyed by the tier's [`TierId`] exactly
//! like [`Design::tier_frosting`], so it survives add, remove, move and undo. A tier absent from
//! the map has the ideal finish (a perfect polish). A design without any surface finish has an
//! empty map, which keeps its behavior and the bytes of its file and its scenes exactly as they
//! were. It changes no geometry, so it never needs a solve, and it changes only through the
//! undoable [`crate::edit::Edit::SetTierSurface`].
//!
//! The faceting machine (where the scratches point) is a per-user preference and is NOT stored
//! here: a saved design holds only what the cutter chose for its tiers and facets, so the same
//! design renders for each cutter's machine.
//!
//! # Tier and facet
//!
//! A [`SurfaceFinish`] names a grade ([`SurfaceGrade`]: a polish preset, a ground preset or
//! Custom) with the values that grade needs, plus the Custom Angle (a fixed scratch direction),
//! No Sweep and the roughness of a frosted facet. A [`TierSurface`] has one finish for the whole
//! tier and, optionally, a different finish for single facets, named by index-wheel position
//! like [`super::TierFrosting::Facets`].
//!
//! # From the design to the renderer
//!
//! The renderer wants one packed [`FacetSurface`] word per facet plane.
//! [`Design::facet_surfaces_from_solved`] gives them in [`Design::planes_from_solved`]'s
//! arrangement (empty when nothing is authored, which is the ideal scene), and
//! [`Design::facet_surfaces_in`] the same for any arrangement built from the same schedule. A
//! frosted facet keeps its frosted finish; the roughness the design states for it (the
//! `ground_alpha` of its finish) becomes its ground word. `.asc` has no notation for surface
//! finish, so none of this reaches an exported `.asc` schedule.

use super::{
    Design, TierFrosting, TierId,
    frosting::{SAME_INDEX_EPSILON, plane_key, same_wheel_position},
};
use glam::DVec3;
use pleochroma::{
    geometry::meet_solver::SolvedTier,
    optics::raytracer::surface::{DEFAULT_SCRATCH_STRENGTH, FacetSurface, PolishPreset},
};
use pleochroma_formats::asc::AscSchedule;
use std::collections::BTreeMap;

/// A design's `f64` finish value narrowed to the `f32` the packed word stores: the one rounding
/// of an `as` cast, without the cast.
fn word_value(value: f64) -> f32 {
    DVec3::splat(value).as_vec3().x
}

/// The roughness `α` of the "Ground (Fine)" grade (a 1200-grit finish).
pub const GROUND_FINE_ALPHA: f64 = 0.30;

/// The roughness `α` of the "Ground (Coarse)" grade (a 600-grit finish).
pub const GROUND_COARSE_ALPHA: f64 = 0.50;

/// The largest polish roughness of a Custom finish, in nanometres (the packed word's range).
pub const MAX_CUSTOM_RQ_NM: f64 = 100.0;

/// The largest anisotropy ratio of a Custom finish (the packed word's range).
pub const MAX_CUSTOM_ANISOTROPY: f64 = 15.0;

/// The polish roughness a new Custom finish starts with, in nanometres.
pub const DEFAULT_CUSTOM_RQ_NM: f64 = 6.0;

/// A named grade of surface finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceGrade {
    /// A perfect polish: the default.
    Ideal,
    /// A 50k to 100k diamond or alumina lap.
    Mirror,
    /// A 14k diamond lap.
    Fine,
    /// An 8k diamond lap.
    Commercial,
    /// A 3k diamond lap.
    Prepolish,
    /// A 1200-grit ground finish.
    GroundFine,
    /// A 600-grit ground finish.
    GroundCoarse,
    /// Roughness, anisotropy and angle typed by the cutter.
    Custom,
}

impl SurfaceGrade {
    /// Every grade, in the order a menu lists them.
    pub const ALL: [Self; 8] = [
        Self::Ideal,
        Self::Mirror,
        Self::Fine,
        Self::Commercial,
        Self::Prepolish,
        Self::GroundFine,
        Self::GroundCoarse,
        Self::Custom,
    ];

    /// The label shown to the user and written to the design file.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ideal => "Ideal",
            Self::Mirror => "Mirror",
            Self::Fine => "Fine",
            Self::Commercial => "Commercial",
            Self::Prepolish => "Prepolish",
            Self::GroundFine => "Ground (Fine)",
            Self::GroundCoarse => "Ground (Coarse)",
            Self::Custom => "Custom",
        }
    }

    /// The grade a label names (ignoring case).
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|grade| grade.label().eq_ignore_ascii_case(label.trim()))
    }

    /// The polish preset of a polish grade.
    #[must_use]
    pub const fn polish_preset(self) -> Option<PolishPreset> {
        match self {
            Self::Mirror => Some(PolishPreset::Mirror),
            Self::Fine => Some(PolishPreset::Fine),
            Self::Commercial => Some(PolishPreset::Commercial),
            Self::Prepolish => Some(PolishPreset::Prepolish),
            Self::Ideal | Self::GroundFine | Self::GroundCoarse | Self::Custom => None,
        }
    }

    /// The roughness `α` of a ground grade.
    #[must_use]
    pub const fn ground_alpha(self) -> Option<f64> {
        match self {
            Self::GroundFine => Some(GROUND_FINE_ALPHA),
            Self::GroundCoarse => Some(GROUND_COARSE_ALPHA),
            Self::Ideal
            | Self::Mirror
            | Self::Fine
            | Self::Commercial
            | Self::Prepolish
            | Self::Custom => None,
        }
    }
}

/// One surface finish: a grade and the values it needs. See the module docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceFinish {
    /// The grade.
    pub grade: SurfaceGrade,
    /// The RMS roughness in nanometres of a Custom polish; `0.0` for every other grade.
    pub rq_nm: f64,
    /// The anisotropy ratio (at least 1) of a Custom finish; `1.0` for every other grade.
    pub aniso: f64,
    /// The Custom Angle: the scratch direction in degrees from the girdle-parallel direction,
    /// ignoring the faceting machine. `None` follows the machine.
    pub lap_deg: Option<f64>,
    /// No Sweep: the fan of scratch directions collapses to the machine's nominal angle.
    pub no_sweep: bool,
    /// The GGX roughness `α` of a Custom ground finish, and of a facet of this finish that is
    /// frosted; `None` is the default roughness (a Custom grade with it set is ground, not
    /// polished).
    pub ground_alpha: Option<f64>,
}

impl SurfaceFinish {
    /// The ideal finish: a perfect polish.
    pub const IDEAL: Self = Self {
        grade: SurfaceGrade::Ideal,
        rq_nm: 0.0,
        aniso: 1.0,
        lap_deg: None,
        no_sweep: false,
        ground_alpha: None,
    };

    /// The finish of `grade` with its defaults (a Custom one starts as a 6 nm polish).
    #[must_use]
    pub const fn of_grade(grade: SurfaceGrade) -> Self {
        let rq_nm = if matches!(grade, SurfaceGrade::Custom) {
            DEFAULT_CUSTOM_RQ_NM
        } else {
            0.0
        };
        Self {
            grade,
            rq_nm,
            ..Self::IDEAL
        }
    }

    /// Whether this is exactly the ideal finish (nothing to store).
    #[must_use]
    pub fn is_ideal(&self) -> bool {
        *self == Self::IDEAL
    }

    /// This finish in canonical form: every value in its range and every value the grade does
    /// not use at its default, so a finish that went through a file compares equal to the one
    /// written.
    #[must_use]
    pub fn sanitised(self) -> Self {
        let finite = |value: f64, fallback: f64| if value.is_finite() { value } else { fallback };
        let custom = self.grade == SurfaceGrade::Custom;
        // The scratch direction and the sweep only matter where a lobe has a direction: a
        // polish, or a Custom finish (a ground preset is round).
        let directional = custom || self.grade.polish_preset().is_some();
        Self {
            grade: self.grade,
            rq_nm: if custom {
                finite(self.rq_nm, DEFAULT_CUSTOM_RQ_NM).clamp(0.0, MAX_CUSTOM_RQ_NM)
            } else {
                0.0
            },
            aniso: if custom {
                finite(self.aniso, 1.0).clamp(1.0, MAX_CUSTOM_ANISOTROPY)
            } else {
                1.0
            },
            lap_deg: self
                .lap_deg
                .filter(|angle| directional && angle.is_finite())
                .map(|angle| angle.rem_euclid(180.0)),
            no_sweep: directional && self.no_sweep,
            ground_alpha: self
                .ground_alpha
                .filter(|alpha| alpha.is_finite())
                .map(|alpha| alpha.clamp(0.001, 1.0)),
        }
    }

    /// The packed word of a facet with this finish; `frosted` says the design froze the facet.
    ///
    /// A frosted facet takes the roughness this finish states (`ground_alpha`, else the grade's
    /// own for a ground grade); with none stated it is [`FacetSurface::IDEAL`], because the
    /// frosted finish alone already names the default ground arm. A facet that is not frosted
    /// takes the grade's polish (a preset at the default Scratch Strength, or the Custom
    /// values), or the ground word of a ground grade at that grade's own roughness (the
    /// roughness stated for a frosted facet does not reach it).
    ///
    /// The packed word quantises `f32` values; the design keeps `f64` so a TOML value
    /// round-trips exactly.
    #[must_use]
    pub fn facet_surface(&self, frosted: bool) -> FacetSurface {
        let alpha = self.ground_alpha.or_else(|| self.grade.ground_alpha());
        let aniso = word_value(self.aniso);
        let word = if frosted {
            match alpha {
                Some(alpha) => FacetSurface::ground(word_value(alpha), aniso),
                None => return FacetSurface::IDEAL,
            }
        } else if let Some(preset) = self.grade.polish_preset() {
            FacetSurface::from_preset(preset, DEFAULT_SCRATCH_STRENGTH)
        } else {
            match self.grade {
                SurfaceGrade::GroundFine => {
                    FacetSurface::ground(word_value(GROUND_FINE_ALPHA), 1.0)
                }
                SurfaceGrade::GroundCoarse => {
                    FacetSurface::ground(word_value(GROUND_COARSE_ALPHA), 1.0)
                }
                SurfaceGrade::Custom => self.ground_alpha.map_or_else(
                    || FacetSurface::polished(word_value(self.rq_nm), aniso),
                    |alpha| FacetSurface::ground(word_value(alpha), aniso),
                ),
                SurfaceGrade::Ideal
                | SurfaceGrade::Mirror
                | SurfaceGrade::Fine
                | SurfaceGrade::Commercial
                | SurfaceGrade::Prepolish => return FacetSurface::IDEAL,
            }
        };
        if word == FacetSurface::IDEAL {
            return word;
        }
        let word = self
            .lap_deg
            .map_or(word, |angle| word.with_custom_angle(word_value(angle)));
        if self.no_sweep {
            word.with_no_sweep()
        } else {
            word
        }
    }
}

impl Default for SurfaceFinish {
    fn default() -> Self {
        Self::IDEAL
    }
}

/// The surface finish of one tier: its own, and the facets that differ. See the module docs.
#[derive(Debug, Clone, PartialEq)]
pub struct TierSurface {
    /// The finish of every facet of the tier that has no entry in [`Self::facets`].
    pub finish: SurfaceFinish,
    /// The facets whose finish differs from the tier's, by index-wheel position: ascending,
    /// without repeats ([`Self::normalised`] keeps that true).
    pub facets: Vec<(f64, SurfaceFinish)>,
}

/// Every tier with a surface finish, keyed by the tier's [`TierId`].
pub type TierSurfaceMap = BTreeMap<TierId, TierSurface>;

impl TierSurface {
    /// A whole-tier finish with no facet differing.
    #[must_use]
    pub const fn of_tier(finish: SurfaceFinish) -> Self {
        Self {
            finish,
            facets: Vec::new(),
        }
    }

    /// This surface in canonical form (finishes sanitised, facet positions finite, ascending
    /// and merged); `None` when it states nothing (the ideal tier with no differing facet).
    ///
    /// This form does not know the index wheel, so a position at the gear and the position `0`
    /// stay two entries; [`Self::normalised_on_gear`] merges them, as the lookup
    /// ([`Self::finish_at_on_gear`]) reads them as one facet.
    #[must_use]
    pub fn normalised(self) -> Option<Self> {
        self.canonical(None)
    }

    /// [`Self::normalised`] on a wheel of `gear` teeth: a position at the gear is the position
    /// `0`, so the two merge into one entry (the one at the gear, the later, wins and keeps the
    /// position of the first).
    #[must_use]
    pub fn normalised_on_gear(self, gear: f64) -> Option<Self> {
        self.canonical(Some(gear.max(1.0)))
    }

    fn canonical(self, gear: Option<f64>) -> Option<Self> {
        let mut facets: Vec<(f64, SurfaceFinish)> = self
            .facets
            .into_iter()
            .filter(|(position, _)| position.is_finite())
            .map(|(position, finish)| (position, finish.sanitised()))
            .collect();
        facets.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The later entry of two equal positions wins, like a later edit.
        let mut merged: Vec<(f64, SurfaceFinish)> = Vec::with_capacity(facets.len());
        for entry in facets {
            match merged.last_mut() {
                Some(last) if (entry.0 - last.0).abs() < SAME_INDEX_EPSILON => *last = entry,
                _ => merged.push(entry),
            }
        }
        if let Some(gear) = gear
            && merged.len() > 1
            && let (Some(&(first, _)), Some(&(last, _))) = (merged.first(), merged.last())
            && first + gear - last < SAME_INDEX_EPSILON
            && let Some((_, finish)) = merged.pop()
        {
            merged[0].1 = finish;
        }
        let finish = self.finish.sanitised();
        // A facet that has the tier's own finish states nothing.
        merged.retain(|(_, facet)| *facet != finish);
        let surface = Self {
            finish,
            facets: merged,
        };
        (!surface.is_default()).then_some(surface)
    }

    /// Whether this states nothing: the ideal tier finish and no differing facet.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.finish.is_ideal() && self.facets.is_empty()
    }

    /// The finish of the facet at index-wheel position `position` on a wheel of `gear` teeth: a
    /// position at the gear is the position `0`.
    #[must_use]
    pub fn finish_at_on_gear(&self, position: f64, gear: f64) -> &SurfaceFinish {
        self.facets
            .iter()
            .find(|&&(at, _)| same_wheel_position(at, position, gear))
            .map_or(&self.finish, |(_, finish)| finish)
    }

    /// This surface with the facet at `position` on a wheel of `gear` teeth given `finish`
    /// (`None` removes its entry, so it follows the tier again). An entry that names the same
    /// facet by another number (a position at the gear is the position `0`) is replaced too, so
    /// no stale twin keeps overriding the facet. Normalised; `None` when nothing is left.
    #[must_use]
    pub fn with_facet(
        mut self,
        position: f64,
        finish: Option<SurfaceFinish>,
        gear: f64,
    ) -> Option<Self> {
        self.facets
            .retain(|&(at, _)| !same_wheel_position(at, position, gear));
        if let Some(finish) = finish {
            self.facets.push((position, finish));
        }
        self.normalised_on_gear(gear)
    }

    /// This surface with every facet position mapped through `map` (a gear change moves the
    /// positions); the tier's own finish is unchanged.
    #[must_use]
    pub fn with_positions_mapped(&self, map: impl Fn(f64) -> f64) -> Option<Self> {
        self.mapped(map).normalised()
    }

    /// [`Self::with_positions_mapped`], normalised on the wheel of `gear` teeth the mapped
    /// positions are on (see [`Self::normalised_on_gear`]).
    #[must_use]
    pub fn with_positions_mapped_on_gear(
        &self,
        gear: f64,
        map: impl Fn(f64) -> f64,
    ) -> Option<Self> {
        self.mapped(map).normalised_on_gear(gear)
    }

    fn mapped(&self, map: impl Fn(f64) -> f64) -> Self {
        Self {
            finish: self.finish,
            facets: self
                .facets
                .iter()
                .map(|&(position, finish)| (map(position), finish))
                .collect(),
        }
    }

    /// The label of the tier's own grade, with the number of facets that differ:
    /// `"Commercial"`, `"Commercial, 2 facets differ"`, `"Ideal, 1 facet differs"`.
    #[must_use]
    pub fn text(&self) -> String {
        self.text_for(self.facets.len())
    }

    /// [`Self::text`] with `differing` as the number of facets that differ.
    fn text_for(&self, differing: usize) -> String {
        let grade = self.finish.grade.label();
        match differing {
            0 => grade.to_owned(),
            1 => format!("{grade}, 1 facet differs"),
            n => format!("{grade}, {n} facets differ"),
        }
    }
}

impl Design {
    /// How the tier CURRENTLY at `index` is finished, `None` when it is ideal throughout.
    #[must_use]
    pub fn tier_surface(&self, index: usize) -> Option<&TierSurface> {
        self.tier_ids
            .get(index)
            .and_then(|id| self.tier_surfaces.get(id))
    }

    /// How many of the facet entries of the tier at `index` name a facet the tier has.
    fn live_surface_facets(&self, index: usize, surface: &TierSurface) -> usize {
        let gear = self.index_wheel_gear();
        self.tiers.get(index).map_or(0, |tier| {
            surface
                .facets
                .iter()
                .filter(|&&(position, _)| {
                    tier.indices
                        .iter()
                        .any(|&at| same_wheel_position(at, position, gear))
                })
                .count()
        })
    }

    /// Whether any tier of the design has a surface finish: a tier whose facet entries all name
    /// positions it no longer has, and whose own finish is ideal, states none.
    #[must_use]
    pub fn has_surface(&self) -> bool {
        !self.tier_surfaces.is_empty()
            && (0..self.tiers.len()).any(|index| {
                self.tier_surface(index).is_some_and(|surface| {
                    !surface.finish.is_ideal() || self.live_surface_facets(index, surface) > 0
                })
            })
    }

    /// What the tier table says about the surface finish of the tier at `index`: `""` for an
    /// ideal tier, else the tier's grade and the number of its facets that differ (entries that
    /// name a position the tier no longer has are not counted).
    #[must_use]
    pub fn tier_surface_text(&self, index: usize) -> String {
        let Some(surface) = self.tier_surface(index) else {
            return String::new();
        };
        surface.text_for(self.live_surface_facets(index, surface))
    }

    /// [`PartialEq`]'s check for the surface finish: equal by tier position, so two designs
    /// that finish the same tiers the same way compare equal whatever their id numbers.
    pub(super) fn tier_surface_eq(&self, other: &Self) -> bool {
        self.positions_eq(
            other,
            self.tier_surfaces.is_empty() && other.tier_surfaces.is_empty(),
            |design, index| design.tier_surface(index),
        )
    }

    /// The surface finish of every facet plane of this design, parallel to
    /// [`Self::planes_from_solved`]'s arrangement (the preform's planes come first); a missing
    /// or [`FacetSurface::IDEAL`] entry is a perfect polish.
    ///
    /// Empty when the design has no surface finish, when nothing it states departs from ideal,
    /// and when `solved` does not fit the tiers. A tier's facets are matched to planes through
    /// the schedule's own plane provenance, so a facet whose plane was deduplicated against an
    /// earlier tier's identical plane shares that one retained plane: the first tier whose facet
    /// states a finish other than ideal for it decides the plane's finish.
    #[must_use]
    pub fn facet_surfaces_from_solved(&self, solved: &[SolvedTier]) -> Vec<FacetSurface> {
        if self.tier_surfaces.is_empty() {
            return Vec::new();
        }
        let Ok(schedule) = self.try_geometry_schedule_from_solved(solved) else {
            return Vec::new();
        };
        self.facet_surfaces_of_schedule(&schedule)
    }

    /// [`Self::facet_surfaces_from_solved`] from the schedule of the solve.
    fn facet_surfaces_of_schedule(&self, schedule: &AscSchedule) -> Vec<FacetSurface> {
        let provenance = self.turned_asc_planes(schedule).provenance;
        let preform_len = self.preform.plane_count();
        let gear = self.index_wheel_gear();
        let girdle_frosted = self.render_effects.girdle_frosted;
        let mut surfaces: Vec<FacetSurface> = Vec::new();
        for (index, tier) in self.tiers.iter().enumerate() {
            let (Some(surface), Some(planes)) = (self.tier_surface(index), provenance.get(index))
            else {
                continue;
            };
            let frosting = self.tier_frosting(index);
            // The girdle band is frosted by the render effect as well as by authored frosting,
            // so its finish word is the frosted one in both cases.
            let girdle = girdle_frosted && tier.is_girdle();
            for (slot, &plane) in planes.iter().enumerate() {
                // A tier without indices (a table, a culet) still has its one plane. It has
                // no wheel position a facet entry could name: it takes the tier's own finish,
                // and only a whole-tier frosting covers it (as `frosted_planes_from_solved`
                // decides).
                let (finish, frosted) = match tier.indices.get(slot) {
                    Some(&position) => (
                        surface.finish_at_on_gear(position, gear),
                        girdle
                            || frosting
                                .is_some_and(|frosting| frosting.covers_on_gear(position, gear)),
                    ),
                    None => (
                        &surface.finish,
                        girdle || matches!(frosting, Some(TierFrosting::Tier)),
                    ),
                };
                let word = finish.facet_surface(frosted);
                if word == FacetSurface::IDEAL {
                    continue;
                }
                let at = preform_len + plane;
                if surfaces.len() <= at {
                    surfaces.resize(at + 1, FacetSurface::IDEAL);
                }
                if let Some(slot) = surfaces.get_mut(at)
                    && *slot == FacetSurface::IDEAL
                {
                    *slot = word;
                }
            }
        }
        surfaces
    }

    /// The surface finish of each of `planes`, parallel to `planes`; empty when none departs
    /// from ideal.
    ///
    /// `planes` is an arrangement built from the same schedule as [`Self::planes_from_solved`]
    /// (the whole stone, or a prefix or subset of its tiers the Cut slider shows). A plane takes
    /// the finish of the plane of the whole stone it is bit for bit equal to, as
    /// [`Self::frosted_planes_in`] matches frosted planes.
    #[must_use]
    pub fn facet_surfaces_in(
        &self,
        solved: &[SolvedTier],
        planes: &[(DVec3, f64)],
    ) -> Vec<FacetSurface> {
        if self.tier_surfaces.is_empty() {
            return Vec::new();
        }
        let Ok(schedule) = self.try_geometry_schedule_from_solved(solved) else {
            return Vec::new();
        };
        let whole_surfaces = self.facet_surfaces_of_schedule(&schedule);
        if whole_surfaces.is_empty() {
            return Vec::new();
        }
        let whole = self.planes_from_schedule(&schedule);
        let by_key: BTreeMap<[u64; 4], FacetSurface> = whole_surfaces
            .iter()
            .enumerate()
            .filter(|(_, word)| **word != FacetSurface::IDEAL)
            .filter_map(|(index, word)| whole.get(index).map(|plane| (plane_key(plane), *word)))
            .collect();
        let surfaces: Vec<FacetSurface> = planes
            .iter()
            .map(|plane| {
                by_key
                    .get(&plane_key(plane))
                    .copied()
                    .unwrap_or(FacetSurface::IDEAL)
            })
            .collect();
        if surfaces.iter().all(|word| *word == FacetSurface::IDEAL) {
            Vec::new()
        } else {
            surfaces
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::raytracer::surface::SurfaceKind;

    #[test]
    fn grade_labels_round_trip_and_unknown_ones_are_refused() {
        for grade in SurfaceGrade::ALL {
            assert_eq!(SurfaceGrade::from_label(grade.label()), Some(grade));
        }
        assert_eq!(
            SurfaceGrade::from_label("  ground (fine) "),
            Some(SurfaceGrade::GroundFine)
        );
        assert_eq!(SurfaceGrade::from_label("Satin"), None);
    }

    #[test]
    fn sanitising_is_idempotent_and_drops_what_a_grade_does_not_use() {
        let messy = SurfaceFinish {
            rq_nm: 40.0,
            aniso: 4.0,
            lap_deg: Some(-30.0),
            no_sweep: true,
            ..SurfaceFinish::of_grade(SurfaceGrade::Commercial)
        }
        .sanitised();
        // A preset takes its Rq and anisotropy from the preset; the scratch direction stays.
        assert_eq!(messy.rq_nm.to_bits(), 0.0f64.to_bits());
        assert_eq!(messy.aniso.to_bits(), 1.0f64.to_bits());
        assert_eq!(messy.lap_deg.map(f64::to_bits), Some(150.0f64.to_bits()));
        assert!(messy.no_sweep);
        assert_eq!(messy.sanitised(), messy);

        // A round ground preset has no scratch direction to keep.
        let ground = SurfaceFinish {
            lap_deg: Some(10.0),
            no_sweep: true,
            ..SurfaceFinish::of_grade(SurfaceGrade::GroundCoarse)
        }
        .sanitised();
        assert_eq!(ground.lap_deg, None);
        assert!(!ground.no_sweep);
        assert!(SurfaceFinish::of_grade(SurfaceGrade::Ideal).is_ideal());
    }

    #[test]
    fn a_finish_becomes_the_matching_packed_word() {
        let ideal = SurfaceFinish::IDEAL;
        assert_eq!(ideal.facet_surface(false), FacetSurface::IDEAL);
        assert_eq!(ideal.facet_surface(true), FacetSurface::IDEAL);

        let commercial = SurfaceFinish::of_grade(SurfaceGrade::Commercial);
        assert_eq!(
            commercial.facet_surface(false),
            FacetSurface::from_preset(PolishPreset::Commercial, DEFAULT_SCRATCH_STRENGTH)
        );
        // Frosted with no roughness stated: the frosted finish alone names the ground arm.
        assert_eq!(commercial.facet_surface(true), FacetSurface::IDEAL);

        let coarse = SurfaceFinish::of_grade(SurfaceGrade::GroundCoarse).facet_surface(false);
        assert_eq!(coarse.kind(), SurfaceKind::Ground);
        assert!((coarse.ground_alpha() - 0.5).abs() < 1e-6);

        let custom_ground = SurfaceFinish {
            ground_alpha: Some(0.25),
            aniso: 2.0,
            ..SurfaceFinish::of_grade(SurfaceGrade::Custom)
        }
        .sanitised()
        .facet_surface(false);
        assert_eq!(custom_ground.kind(), SurfaceKind::Ground);
        assert!((custom_ground.anisotropy() - 2.0).abs() < 0.07);
    }

    #[test]
    fn a_facet_entry_overrides_the_tier_and_a_gear_change_moves_it() {
        let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine))
            .with_facet(
                24.0,
                Some(SurfaceFinish::of_grade(SurfaceGrade::Prepolish)),
                96.0,
            )
            .expect("states a finish");
        assert_eq!(
            tier.finish_at_on_gear(24.0, 96.0).grade,
            SurfaceGrade::Prepolish
        );
        assert_eq!(tier.finish_at_on_gear(0.0, 96.0).grade, SurfaceGrade::Fine);
        assert_eq!(tier.text(), "Fine, 1 facet differs");

        let moved = tier
            .with_positions_mapped(|position| position * 2.0)
            .expect("still states a finish");
        assert_eq!(
            moved.finish_at_on_gear(48.0, 96.0).grade,
            SurfaceGrade::Prepolish
        );
        assert_eq!(
            moved.finish_at_on_gear(24.0, 96.0).grade,
            SurfaceGrade::Fine
        );

        // Removing the last entry of an ideal tier leaves nothing to store.
        let only = TierSurface::of_tier(SurfaceFinish::IDEAL)
            .with_facet(
                1.0,
                Some(SurfaceFinish::of_grade(SurfaceGrade::Mirror)),
                96.0,
            )
            .expect("states a finish");
        assert_eq!(only.with_facet(1.0, None, 96.0), None);
    }

    /// An entry stored at the gear (96) and the facet typed as 0 are one
    /// facet; clearing or setting it by either number replaces the entry (`with_facet` compares
    /// on the ring, not with a plain `< 1e-6`) and leaves no stale twin for
    /// `finish_at_on_gear` to find first.
    #[test]
    fn a_facet_entry_at_the_gear_and_at_zero_are_one_entry() {
        let mirror = SurfaceFinish::of_grade(SurfaceGrade::Mirror);
        let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine))
            .with_facet(96.0, Some(mirror), 96.0)
            .expect("states a finish");
        let cleared = tier
            .clone()
            .with_facet(0.0, None, 96.0)
            .expect("tier stays");
        assert!(
            cleared.facets.is_empty(),
            "the entry at 96 follows the tier again"
        );
        let reset = tier
            .with_facet(
                0.0,
                Some(SurfaceFinish::of_grade(SurfaceGrade::Prepolish)),
                96.0,
            )
            .expect("states a finish");
        assert_eq!(reset.facets.len(), 1);
        assert_eq!(
            reset.finish_at_on_gear(96.0, 96.0).grade,
            SurfaceGrade::Prepolish
        );
    }
}
