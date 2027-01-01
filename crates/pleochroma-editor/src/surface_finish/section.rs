//! The Tier tab's Surface Finish section: the grade list, the facet override list, the
//! inspector's controls and the [`Edit::SetTierSurface`] each of them commits.

use pleochroma::{cast::f64_to_f32, optics::raytracer::surface::SurfaceKind};
use pleochroma_cut_core::{Design, Edit, SurfaceFinish, SurfaceGrade, TierSurface};
use pleochroma_formats::native::same_wheel_position;

/// The first entry of a facet's override list: the facet takes its tier's finish.
pub const FOLLOW_TIER: &str = "Follow Tier";

/// The grade labels in menu order (`SurfaceGrade::ALL`).
#[must_use]
pub fn grade_labels() -> Vec<&'static str> {
    SurfaceGrade::ALL
        .into_iter()
        .map(SurfaceGrade::label)
        .collect()
}

/// The grade at menu position `index`.
#[must_use]
pub fn grade_at(index: i32) -> Option<SurfaceGrade> {
    usize::try_from(index)
        .ok()
        .and_then(|position| SurfaceGrade::ALL.get(position).copied())
}

/// The menu position of `grade`.
#[must_use]
pub fn grade_index(grade: SurfaceGrade) -> i32 {
    SurfaceGrade::ALL
        .iter()
        .position(|&candidate| candidate == grade)
        .and_then(|position| i32::try_from(position).ok())
        .unwrap_or(0)
}

/// `old` moved to `grade`, keeping the old choices the new grade can use.
///
/// The new grade's own values apply; the old Custom Angle, No Sweep and frosted roughness are kept
/// where the new grade can use them. Picking Custom again keeps its Rq and
/// anisotropy. Picking it from another grade starts from the Custom defaults, and never inherits
/// a frosted roughness, which would make it a ground finish.
#[must_use]
pub fn finish_with_grade(old: &SurfaceFinish, grade: SurfaceGrade) -> SurfaceFinish {
    let mut finish = SurfaceFinish::of_grade(grade);
    if grade == SurfaceGrade::Custom && old.grade == SurfaceGrade::Custom {
        finish.rq_nm = old.rq_nm;
        finish.aniso = old.aniso;
    }
    finish.lap_deg = old.lap_deg;
    finish.no_sweep = old.no_sweep;
    if grade != SurfaceGrade::Custom || old.grade == SurfaceGrade::Custom {
        finish.ground_alpha = old.ground_alpha;
    }
    finish.sanitised()
}

/// The values of the inspector's controls for the loaded tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceControls {
    /// The RMS roughness in nanometres of a Custom grade.
    pub rq_nm: f32,
    /// The anisotropy ratio of a Custom grade.
    pub aniso: f32,
    /// Whether the Custom Angle is set.
    pub use_angle: bool,
    /// The Custom Angle in degrees from the girdle-parallel direction.
    pub angle_deg: f32,
    /// Whether the sweep is collapsed to the machine's nominal angle.
    pub no_sweep: bool,
}

/// `base` with the controls' values, dropping what the grade does not use.
///
/// Rq and anisotropy for a Custom grade, the Custom Angle (when `use_angle`) and No Sweep for any
/// grade that has a scratch direction. Sanitised, so a value the grade does not use is dropped.
#[must_use]
pub fn finish_from_controls(base: &SurfaceFinish, controls: &SurfaceControls) -> SurfaceFinish {
    let mut finish = *base;
    if base.grade == SurfaceGrade::Custom {
        finish.rq_nm = f64::from(controls.rq_nm);
        finish.aniso = f64::from(controls.aniso);
    }
    finish.lap_deg = controls.use_angle.then(|| f64::from(controls.angle_deg));
    finish.no_sweep = controls.no_sweep;
    finish.sanitised()
}

/// `current` with its tier-wide finish replaced by `finish`; the facets that differ stay as they
/// were. Normalised: `None` when nothing is left to state.
#[must_use]
pub fn tier_with_finish(
    current: Option<&TierSurface>,
    finish: SurfaceFinish,
) -> Option<TierSurface> {
    TierSurface {
        finish,
        facets: current.map_or_else(Vec::new, |surface| surface.facets.clone()),
    }
    .normalised()
}

/// The override list entry of the facet at `position` on an index wheel of `gear` teeth (so `0`
/// and the gear are one tooth): `0` follows the tier, else `1` plus the menu position of the
/// facet's grade.
#[must_use]
pub fn facet_option_of(surface: Option<&TierSurface>, position: f64, gear: f64) -> i32 {
    surface.map_or(0, |surface| {
        let finish = surface.finish_at_on_gear(position, gear);
        // A facet without an entry of its own answers with the tier's finish itself.
        if std::ptr::eq(finish, &raw const surface.finish) {
            0
        } else {
            grade_index(finish.grade) + 1
        }
    })
}

/// The override-list entry `tier_with_facet_option` refused: not a position of the facet's
/// finish list.
#[derive(Debug, PartialEq, Eq)]
pub struct InvalidFacetFinish;

/// `current` with the facet at `position` set to override-list entry `option`: `0` follows the
/// tier again, otherwise the facet takes that grade (with the tier's scratch choices).
///
/// # Errors
///
/// [`InvalidFacetFinish`] when `option` is not an entry of the facet's finish list. A valid clear
/// can leave no surface.
pub fn tier_with_facet_option(
    current: Option<&TierSurface>,
    position: f64,
    option: i32,
    gear: f64,
) -> Result<Option<TierSurface>, InvalidFacetFinish> {
    let base = current
        .cloned()
        .unwrap_or_else(|| TierSurface::of_tier(SurfaceFinish::IDEAL));
    let finish = if option == 0 {
        None
    } else {
        let grade = option
            .checked_sub(1)
            .and_then(grade_at)
            .ok_or(InvalidFacetFinish)?;
        Some(finish_with_grade(&base.finish, grade))
    };
    Ok(base.with_facet(position, finish, gear))
}

/// The label of a facet position in the override list: `24`, `12.5`.
///
/// A position on a whole tooth of the `gear`-tooth wheel (by the shared wheel rule, so
/// `-0.0000004` is the tooth `0`) is labelled by that tooth, and a position at the gear is the
/// tooth `0`.
#[must_use]
pub fn position_label(position: f64, gear: f64) -> String {
    let tooth = position.round();
    if same_wheel_position(position, tooth, gear) {
        // `+ 0.0` turns a negative zero into a plain `0`.
        format!("{:.0}", tooth.rem_euclid(gear.max(1.0)) + 0.0)
    } else {
        format!("{position}")
    }
}

/// What the inspector shows of the loaded tier's surface finish.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceSection {
    /// The menu position of the tier's grade.
    pub grade: i32,
    /// The inspector's controls for the loaded tier.
    pub controls: SurfaceControls,
    /// Whether the tier's grade is Custom.
    pub is_custom: bool,
    /// Whether the grade has a scratch direction (a polish or Custom).
    pub directional: bool,
    /// The tier table's text for the tier's finish.
    pub summary: String,
    /// Labels of the tier's facets in the override list.
    pub facet_labels: Vec<String>,
    /// Positions of the tier's facets.
    pub facet_positions: Vec<f32>,
    /// The facet row's pick, clamped to the tier's facets.
    pub facet_pick: i32,
    /// The override-list entry of the picked facet.
    pub facet_option: i32,
}

/// The inspector section of the tier at `tier` (`None`: no tier loaded), with the facet row on
/// `facet_pick` (clamped to the tier's facets).
#[must_use]
pub fn surface_section(design: &Design, tier: Option<usize>, facet_pick: i32) -> SurfaceSection {
    let surface = tier.and_then(|index| design.tier_surface(index));
    let finish = surface.map_or(SurfaceFinish::IDEAL, |surface| surface.finish);
    let indices: &[f64] = tier
        .and_then(|index| design.tiers.get(index))
        .map_or(&[], |tier| tier.indices.as_slice());
    let last = i32::try_from(indices.len().saturating_sub(1)).unwrap_or(0);
    let pick = facet_pick.clamp(0, last);
    let picked = usize::try_from(pick)
        .ok()
        .and_then(|position| indices.get(position))
        .copied();
    let custom = finish.grade == SurfaceGrade::Custom;
    let gear = f64::from(design.meta.gear_teeth_abs().max(1));
    SurfaceSection {
        grade: grade_index(finish.grade),
        controls: SurfaceControls {
            rq_nm: if custom {
                f64_to_f32(finish.rq_nm)
            } else {
                6.0
            },
            aniso: if custom {
                f64_to_f32(finish.aniso)
            } else {
                1.0
            },
            use_angle: finish.lap_deg.is_some(),
            angle_deg: finish.lap_deg.map_or(0.0, f64_to_f32),
            no_sweep: finish.no_sweep,
        },
        is_custom: custom,
        directional: custom || finish.grade.polish_preset().is_some(),
        summary: tier.map_or_else(String::new, |index| design.tier_surface_text(index)),
        facet_labels: indices.iter().map(|&at| position_label(at, gear)).collect(),
        facet_positions: indices.iter().map(|&at| f64_to_f32(at)).collect(),
        facet_pick: pick,
        facet_option: picked.map_or(0, |at| facet_option_of(surface, at, gear)),
    }
}

/// The facet override list's entries: [`FOLLOW_TIER`], then every grade in menu order.
#[must_use]
pub fn facet_option_names() -> Vec<&'static str> {
    std::iter::once(FOLLOW_TIER).chain(grade_labels()).collect()
}

/// The edit that replaces the surface finish of the tier at `index` with `surface`, normalised.
///
/// `None` when `index` is out of range or the normalised surface is already the stored one (so no
/// empty undo step is written).
#[must_use]
pub fn surface_edit(design: &Design, index: usize, surface: Option<TierSurface>) -> Option<Edit> {
    if index >= design.tiers.len() {
        return None;
    }
    let surface = surface.and_then(TierSurface::normalised);
    if design.tier_surface(index) == surface.as_ref() {
        return None;
    }
    Some(Edit::SetTierSurface { index, surface })
}

/// How a tier is finished, as the Finish switch of the Tier form shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TierFinish {
    /// Neither frosted as a whole nor ground.
    Polished,
    /// Frosted as a whole.
    Frosted,
    /// Ground by its own surface finish.
    Ground,
}

/// The tier-wide finish of the tier at `index`, when it is a ground one.
fn ground_finish(design: &Design, index: usize) -> Option<SurfaceFinish> {
    let finish = design.tier_surface(index)?.finish;
    matches!(finish.facet_surface(false).kind(), SurfaceKind::Ground).then_some(finish)
}

/// How the tier at `index` is finished; `Polished` when there is no such tier.
#[must_use]
pub fn tier_finish(design: &Design, index: usize) -> TierFinish {
    if design.tier_is_frosted(index) {
        TierFinish::Frosted
    } else if ground_finish(design, index).is_some() {
        TierFinish::Ground
    } else {
        TierFinish::Polished
    }
}

/// The line under the switch of a ground tier, else `""`.
#[must_use]
pub fn ground_note(design: &Design, index: usize) -> String {
    match (tier_finish(design, index), ground_finish(design, index)) {
        (TierFinish::Ground, Some(finish)) => format!(
            "This tier is ground: {}. Choose Polished or Frosted to change it.",
            finish.grade.label()
        ),
        _ => String::new(),
    }
}

/// The edit that polishes the tier: no frosting and no ground grade. `None` when it is polished.
#[must_use]
pub fn polish_edit(design: &Design, index: usize) -> Option<Edit> {
    let unfrost = design
        .tier_frosting(index)
        .is_some()
        .then_some(Edit::SetTierFrosting {
            index,
            frosting: None,
        });
    let ungrind = ground_finish(design, index).and_then(|_| {
        let surface = tier_with_finish(design.tier_surface(index), SurfaceFinish::IDEAL);
        surface_edit(design, index, surface)
    });
    match (unfrost, ungrind) {
        (Some(frosting), Some(surface)) => Some(Edit::Batch(vec![frosting, surface])),
        (frosting, surface) => frosting.or(surface),
    }
}

/// The tier position `shown` names among `tier`'s facets, as the design stores it.
///
/// That is the tier's own value whose `f32` is `shown` (the chips carry positions as `f32`),
/// or else the one at the same place on the index wheel (`96` names a stored `0` on a wheel
/// of 96). `None` when no facet or more than one answers.
#[must_use]
pub fn stored_facet_position(design: &Design, tier: usize, shown: f32) -> Option<f64> {
    if !shown.is_finite() {
        return None;
    }
    let indices = &design.tiers.get(tier)?.indices;
    let gear = f64::from(design.meta.gear_teeth_abs().max(1));
    let only = |names: &dyn Fn(f64) -> bool| {
        let mut matches = indices.iter().copied().filter(|&stored| names(stored));
        let stored = matches.next()?;
        matches.next().is_none().then_some(stored)
    };
    if indices
        .iter()
        .any(|&stored| f64_to_f32(stored).to_bits() == shown.to_bits())
    {
        only(&|stored| f64_to_f32(stored).to_bits() == shown.to_bits())
    } else {
        only(&|stored| same_wheel_position(stored, f64::from(shown), gear))
    }
}

/// The sentence for a facet position that no longer names exactly one facet of its tier.
pub const FACET_POSITION_GONE: &str = "The facet position no longer identifies a single facet.";

/// Why a finish chosen for one facet cannot be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FacetFinishRefusal {
    /// The shown position names no single facet of the tier.
    FacetGone,
    /// The entry is not one of the facet's finish list.
    NotAFinish,
}

impl std::fmt::Display for FacetFinishRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::FacetGone => FACET_POSITION_GONE,
            Self::NotAFinish => "Choose a finish from the facet's finish list.",
        })
    }
}

impl std::error::Error for FacetFinishRefusal {}

/// The surface of the tier at `tier` with override-list entry `option` set on the facet whose
/// shown position is `shown` (see [`stored_facet_position`] and [`tier_with_facet_option`]).
///
/// # Errors
///
/// [`FacetFinishRefusal::FacetGone`] when `shown` names no single facet of the tier, and
/// [`FacetFinishRefusal::NotAFinish`] when `option` is not an entry of the facet's finish list.
pub fn tier_with_shown_facet_option(
    design: &Design,
    tier: usize,
    shown: f32,
    option: i32,
) -> Result<Option<TierSurface>, FacetFinishRefusal> {
    let position =
        stored_facet_position(design, tier, shown).ok_or(FacetFinishRefusal::FacetGone)?;
    let gear = f64::from(design.meta.gear_teeth_abs().max(1));
    tier_with_facet_option(design.tier_surface(tier), position, option, gear)
        .map_err(|InvalidFacetFinish| FacetFinishRefusal::NotAFinish)
}
