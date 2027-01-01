//! The shared lighting and wording for editor ratings.

mod comparison;
mod copied;
mod light;

pub use comparison::{ComparisonFigures, comparison_notes, popover_light_sentence};
pub use copied::{light_active_line, light_budget_line};
pub use light::{
    FigureReadout, LIGHT_SHARE_NAMES, LadderCell, LightBlock, LightKey, LightView, MeasuredView,
    figure_readout,
};

use crate::{
    solve_policy::{gpu_planes, usable_geometry},
    sweep::NoStoneReason,
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{
        AxisProfile, FaceAppearance, FinishedStone, GemOpticalMetrics, SweepProgress,
        WorkerSpawnError, canonical_environment,
        evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_finished, evaluate_gem_optical_metrics_finished_while,
    },
    geometry::{
        GpuFacetPlane, StoneGeometry, ToolPrimitive,
        meet_solver::{SolveStrategy, SolvedTier},
        stone_metrics::{SolidMesh, SolidMetrics, SolidStatus, build_solid_mesh_and_measure},
    },
    optics::{
        LightingPreset,
        materials::GemMaterial,
        raytracer::{EnvironmentSource, FacetFinish, camera::FACE_UP_PITCH},
    },
};
use pleochroma_cut_core::{
    AlignedMasts, CANONICAL_LIGHTING_PRESET, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design,
    ManufacturabilityWarning, check_manufacturability_with_geometry, design::ConcaveResolveError,
};
use pleochroma_solid::mesh_cache::incomplete_sentence;

/// The preset for rating paths that take a lighting configuration.
pub const RATING_LIGHTING: LightingPreset = CANONICAL_LIGHTING_PRESET;

/// The name of the rating environment in editor text.
pub const GRADING_TRAY: &str = "the grading tray";

/// The line under a figures card's title: `Under {label}, head shadow {n}\u{b0}`.
///
/// `label` is what [`caption_lighting`] calls the lighting, or the file name of a map.
/// `head_deg` is the head shadow the figures were scored with; `None`, and an angle that
/// rounds to no whole degree, read `no head shadow`.
#[must_use]
pub fn scored_under_caption(label: &str, head_deg: Option<f32>) -> String {
    format!("Under {label}, {}", head_words(head_deg))
}

/// The facts of [`scored_under_caption`] as a line of a copied text:
/// `Scored under {label}, head shadow {n}\u{b0}`.
#[must_use]
pub fn scored_under_line(label: &str, head_deg: Option<f32>) -> String {
    format!("Scored under {label}, {}", head_words(head_deg))
}

/// The second sentence of the Extinction tooltip: the part of the face that reads dark because
/// it shows the viewer's head.
///
/// It is the head's share of the face, not the light the head keeps back. Empty while the share
/// is not known; a measured zero says so.
#[must_use]
pub fn extinction_head_sentence(appearance: Option<&FaceAppearance>) -> String {
    appearance.map_or_else(String::new, |face| {
        format!(
            "{:.0} % of the face shows your own shadow.",
            face.extinct_by_head_pct
        )
    })
}

/// The head shadow as a caption words it, the angle as a whole number.
fn head_words(head_deg: Option<f32>) -> String {
    head_deg
        .map(f32::round)
        .filter(|degrees| degrees.is_finite() && *degrees > 0.0)
        .map_or_else(
            || "no head shadow".to_owned(),
            |degrees| format!("head shadow {degrees:.0}\u{b0}"),
        )
}

/// What a caption adds when the figures show another material than the design's:
/// `, shown as {material}`. An empty name adds nothing.
#[must_use]
pub fn caption_material_suffix(material: &str) -> String {
    if material.is_empty() {
        String::new()
    } else {
        format!(", shown as {material}")
    }
}

/// The short name of a lighting, the one under its tile in the lighting gallery.
#[must_use]
pub const fn lighting_short_name(preset: LightingPreset) -> &'static str {
    match preset {
        LightingPreset::LightTent => "Light Tent",
        LightingPreset::IsoHemisphere => "Grading Tray",
        LightingPreset::WhiteTray => "White Tray",
        LightingPreset::ShopLights => "Jewelry Shop",
        LightingPreset::WindowDaylight => "Window Daylight",
        LightingPreset::DaylightDome => "Sky, No Sun",
        LightingPreset::DaylightSun => "Sky + Sun",
        LightingPreset::Daylight => "D65 Daylight",
        LightingPreset::Incandescent => "Incandescent",
        LightingPreset::IlluminantA => "Incandescent A",
        LightingPreset::RingLights => "Ring Lights",
        LightingPreset::DarkSpotlight => "Dark Spotlight",
        LightingPreset::Aset => "Contrast View",
        LightingPreset::UvLamp365 => "UV 365 nm",
        LightingPreset::UvLamp395 => "UV 395 nm",
    }
}

/// What a caption calls a lighting.
///
/// [`GRADING_TRAY`] for the Grading tray and for the Contrast view, whose figures are those
/// of the grading tray; the short name otherwise.
#[must_use]
pub const fn caption_lighting(preset: LightingPreset) -> &'static str {
    match preset {
        LightingPreset::IsoHemisphere | LightingPreset::Aset => GRADING_TRAY,
        _ => lighting_short_name(preset),
    }
}

/// The environment for direct optical measurements, independent of the viewport.
///
/// It is the standard of the tilt curves and the optimizations ([`canonical_environment`]):
/// the standard sky, a head of 16 degrees with the picture's edge, 589.3 nm, a clear stone,
/// one eye direction per pose and the face grid. A rating is never handed a viewed
/// environment.
#[must_use]
pub const fn rating_environment() -> EnvironmentSource<'static> {
    canonical_environment()
}

/// Sweep and Compare look straight down at the same finished stone.
pub(crate) fn table_up(stone: FinishedStone<'_>, material: &GemMaterial) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished(stone, material, 0.0, FACE_UP_PITCH, rating_environment())
}

/// The same table-up rating with cancellation throughout the pose trace.
pub(crate) fn table_up_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<GemOpticalMetrics> {
    evaluate_gem_optical_metrics_finished_while(
        stone,
        material,
        (0.0, FACE_UP_PITCH),
        rating_environment(),
        cancelled,
    )
}

/// `Ok(None)` means cancellation, `Err` that a pose worker could not be started (no pose ran).
/// Callers handle unmeasured axes separately.
pub(crate) fn tilt_profiles(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    evaluate_all_axes_profiles_stepped_finished_threaded(stone, material, threads, step)
}

/// One checked solve supplies the optical geometry and the sweep's yield figures.
///
/// It keeps the flat stone's mesh and figures, so the manufacturability check reads them
/// instead of arranging the flat stone a second time.
pub(crate) struct PreparedStone {
    planes: Vec<(DVec3, f64)>,
    solid: SolidMetrics,
    flat: SolidMetrics,
    mesh: SolidMesh,
    gpu: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
}

impl PreparedStone {
    /// Prepares `design` with the masts `solved` for measuring and scoring, or says in a
    /// sentence why it cannot be measured.
    ///
    /// # Errors
    ///
    /// A sentence for the reason [`Self::prepare`] gives.
    pub(crate) fn new(design: &Design, solved: &[SolvedTier]) -> Result<Self, String> {
        Self::prepare(design, solved).map_err(|reason| reason.to_string())
    }

    /// [`Self::new`] with the typed refusal.
    ///
    /// # Errors
    ///
    /// [`NoStoneReason::StaleSolve`] when `solved` does not have one entry per tier of
    /// `design`; otherwise the reason the stone cannot be measured, whose sentence is the
    /// one [`Self::new`] returns.
    pub(crate) fn prepare(design: &Design, solved: &[SolvedTier]) -> Result<Self, NoStoneReason> {
        let masts = AlignedMasts::try_new(design, solved).map_err(|_| NoStoneReason::StaleSolve)?;
        if !usable_geometry(design, solved) {
            return Err(solve_failure(design, solved));
        }
        // The plane builder narrows mast heights before the arrangement is built.
        if solved
            .iter()
            .any(|tier| !pleochroma::cast::f64_to_f32(tier.mast).is_finite())
        {
            return Err(NoStoneReason::DoesNotSolve(
                "A facet plane lies outside the tracer's range.".to_owned(),
            ));
        }
        let planes = design.planes_from_aligned(&masts);
        let rough = design.preform.plane_count();
        if planes.len() <= rough {
            return Err(NoStoneReason::DoesNotSolve(
                "There are no facets to measure.".to_owned(),
            ));
        }
        let gpu = gpu_planes(&planes).ok_or_else(|| {
            NoStoneReason::DoesNotSolve(
                "A facet plane cannot be represented for tracing.".to_owned(),
            )
        })?;
        let (status, metrics) = build_solid_mesh_and_measure(&planes);
        let SolidStatus::Closed(mesh) = status else {
            return Err(NoStoneReason::DoesNotClose);
        };
        // A closed preform alone is not a cut stone. An indexless table can
        // supply a real face, so check the built mesh instead of index counts.
        if !mesh
            .rings
            .iter()
            .any(|(plane, ring)| *plane >= rough && ring.len() >= 3)
        {
            return Err(NoStoneReason::DoesNotSolve(
                "No facet reaches the rough at this angle.".to_owned(),
            ));
        }
        let flat = metrics.ok_or(NoStoneReason::CannotMeasure)?;
        let (tools, _) = design.concave_tools_from_planes(&planes).map_err(|error| {
            NoStoneReason::DoesNotSolve(match error {
                ConcaveResolveError::Incomplete(reason) => incomplete_sentence(reason),
                ConcaveResolveError::Invalid { error, .. } => {
                    format!("The concave tools cannot be placed. {error}")
                }
                _ => "The concave tools cannot be placed. Check the concave tiers.".to_owned(),
            })
        })?;
        let solid = finished_metrics(flat, &planes, &tools)?;
        let finishes = design.facet_finishes_from_solved(solved, &gpu);
        Ok(Self {
            planes,
            solid,
            flat,
            mesh,
            gpu,
            tools,
            finishes,
        })
    }

    pub(crate) fn planes(&self) -> &[(DVec3, f64)] {
        &self.planes
    }

    pub(crate) fn finished(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.gpu,
                tools: &self.tools,
            },
            &self.finishes,
        )
    }

    pub(crate) const fn volume(&self) -> f64 {
        self.solid.volume
    }

    pub(crate) fn has_girdle(&self) -> bool {
        self.solid
            .girdle_thickness
            .is_some_and(|thickness| thickness > 0.0)
    }

    /// The manufacturability warnings of this stone: the facet and authored checks and the
    /// concave tools, read from the mesh and figures already measured instead of arranging
    /// the flat stone again.
    pub(crate) fn manufacturability(
        &self,
        design: &Design,
        solved: &[SolvedTier],
    ) -> Vec<ManufacturabilityWarning> {
        check_manufacturability_with_geometry(
            design,
            solved,
            Some(&self.mesh),
            Some(&self.flat),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        )
    }
}

/// Check the volume used for optical ratings and sweep yield. Pass the
/// measured closed shell of `planes` and all tools placed on that shell.
/// A flat cut keeps its original metrics. A carved cut must finish reconstruction
/// and leave a finite, positive volume before any rating can be reported.
///
/// # Errors
///
/// [`NoStoneReason::CarvedStoneOpen`] when reconstruction does not finish, or when the
/// carved stone does not close or leaves no finite, positive volume.
pub(crate) fn finished_metrics(
    flat: SolidMetrics,
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
) -> Result<SolidMetrics, NoStoneReason> {
    Design::carved_metrics_checked(Some(flat), planes, tools)
        .map_err(|reason| NoStoneReason::CarvedStoneOpen(incomplete_sentence(reason)))?
        .filter(|metrics| metrics.volume.is_finite() && metrics.volume > 0.0)
        .ok_or_else(|| {
            NoStoneReason::CarvedStoneOpen("The carved stone has no measurable volume.".to_owned())
        })
}

/// Why a checked solve cannot be used for a stone, as a typed reason.
fn solve_failure(design: &Design, solved: &[SolvedTier]) -> NoStoneReason {
    if design.exceeds_plane_cap() {
        return NoStoneReason::TooManyPlanes(
            "The design exceeds the plane limit. Reduce symmetry or split the design.".to_owned(),
        );
    }
    let failed = solved
        .iter()
        .filter(|tier| matches!(tier.strategy, SolveStrategy::Failed))
        .count();
    if failed > 0 {
        return NoStoneReason::TiersNotPlaced(failed);
    }
    NoStoneReason::DoesNotSolve(
        "A tier has a nonfinite mast height. Check its depth rule.".to_owned(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sweep::RowMetrics;
    use pleochroma::{
        color::metrics::evaluate_gem_optical_metrics_finished_core, geometry::cuts::StandardGemCuts,
    };

    /// Keep a complete flat solve and break only the first concave tool.
    pub fn unplaceable_design() -> (Design, Vec<SolvedTier>) {
        let mut design = Design::concave_fixture();
        let solved = design.solve().expect("pinned flat facets");
        let planes = design.planes_from_solved(&solved);
        let (tools, _) = design
            .concave_tools_from_planes(&planes)
            .expect("the original tools resolve");
        assert_ne!(tools, [] as [ToolPrimitive; 0]);
        design.concave_tiers[0].diameter_ratio = -1.0;
        assert!(matches!(
            design.concave_tools_from_planes(&planes),
            Err(ConcaveResolveError::Invalid { .. })
        ));
        (design, solved)
    }

    #[test]
    fn carving_away_the_solid_cannot_reuse_the_flat_volume() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("pinned flat facets");
        let planes = design.planes_from_solved(&solved);
        let (tools, _) = design.concave_tools_from_planes(&planes).expect("tools");
        // The last placement is the spherical dimple. Center it on a small
        // solid wholly inside the sphere, leaving no material to measure.
        let mut sphere = *tools.last().expect("the fixture has dimples");
        sphere.origin[..3].fill(0.0);
        let mut small = design.preform.planes();
        let radius = f64::from(sphere.origin[3]);
        assert!(radius > 0.0);
        for (_, offset) in &mut small {
            *offset = radius / 4.0;
        }
        let (_, flat) = build_solid_mesh_and_measure(&small);
        let flat = flat.expect("closed block");
        assert!(finished_metrics(flat, &small, &[]).is_ok());
        assert!(finished_metrics(flat, &small, &[sphere]).is_err());
    }

    #[test]
    fn rating_matches_the_canonical_trace_and_differs_from_ring_lights() {
        assert_eq!(GRADING_TRAY, "the grading tray");
        assert_eq!(RATING_LIGHTING, CANONICAL_LIGHTING_PRESET);
        assert_ne!(RATING_LIGHTING, LightingPreset::RingLights);
        let planes = StandardGemCuts::standard_round_brilliant();
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let material = GemMaterial::diamond();
        let trace = |environment| {
            let metrics = evaluate_gem_optical_metrics_finished(
                stone,
                &material,
                0.0,
                std::f32::consts::FRAC_PI_2,
                environment,
            );
            assert!(metrics.measured && metrics.fire_and_scintillation_measured);
            let figures = [
                metrics.brilliance_pct,
                metrics.windowing_pct,
                metrics.extinction_pct,
                metrics.fire_index,
                metrics.scintillation_pct,
            ]
            .map(f32::to_bits);
            (figures, metrics.budget)
        };
        let expected = trace(canonical_environment());
        assert!(
            expected.1.is_some(),
            "the standard sky splits light into shares"
        );
        assert_eq!(trace(rating_environment()), expected);
        let other = trace(LightingPreset::RingLights.studio(1.0, 0.85, 0.95));
        assert_ne!(other.0, expected.0);
        assert!(other.1.is_none(), "a rig has no shares");
    }

    /// Fails when the row's words or tooltip change, two skies are exchanged, a figure is
    /// not rounded to a whole percent, or a row is written without values.
    #[test]
    fn the_other_skies_row_has_its_exact_wording() {
        // 61.2 rounds to 61, 55.0 stays 55, 47.6 rounds to 48.
        let rows = comparison_notes(&ComparisonFigures {
            other_skies: Some([61.2, 55.0, 47.6]),
            ..ComparisonFigures::default()
        });
        assert_eq!(
            rows,
            [(
                "Other skies: even 61 % \u{b7} fading 55 % \u{b7} brightest at 45\u{b0} 48 %"
                    .to_owned(),
                "Brilliance plus Glare at this pose under three model skies, with a hard-edged \
                 head of 10\u{b0}. For comparing with figures from elsewhere."
                    .to_owned(),
            )]
        );
        assert_eq!(
            comparison_notes(&ComparisonFigures::default()),
            [] as [(String, String); 0]
        );
    }

    /// Fails when one of the three texts or tooltips differs from its exact wording, the rows leave
    /// the table's order or stand before "Other skies", a value is taken for another row, an
    /// absent value gets a row or a measured zero gets none.
    #[test]
    fn the_fire_and_rock_rows_have_their_exact_wording() {
        const ROCK: &str = "How differently the face looks between two views 6\u{b0} apart. \
                            Higher looks more glittering.";
        const NOT_JUDGED: &str = "Light whose colors leave through different facets; the Fire \
                                  figure leaves it out.";
        const SPREAD: &str =
            "The mean angle between the blue and the red of the light that comes back.";
        let row = |text: &str, tip: &str| (text.to_owned(), tip.to_owned());
        // 12.6 rounds to 13, 3.4 to 3; the spread keeps two decimals.
        let all = ComparisonFigures {
            other_skies: Some([61.0, 55.0, 48.0]),
            rock_difference: Some(12.6),
            fire_unpaired_pct: Some(3.4),
            fire_spread_deg: Some(0.75),
        };
        let rows = comparison_notes(&all);
        assert_eq!(rows.len(), 4);
        assert!(rows[0].0.starts_with("Other skies: "), "{rows:?}");
        assert_eq!(
            rows[1..],
            [
                row("Rock difference 13", ROCK),
                row("Fire not judged 3 %", NOT_JUDGED),
                row("Mean color spread 0.75\u{b0}", SPREAD),
            ]
        );
        // Each value alone gives its own row; a zero is a value.
        for (figures, wanted) in [
            (
                ComparisonFigures {
                    rock_difference: Some(0.0),
                    ..ComparisonFigures::default()
                },
                row("Rock difference 0", ROCK),
            ),
            (
                ComparisonFigures {
                    fire_unpaired_pct: Some(0.0),
                    ..ComparisonFigures::default()
                },
                row("Fire not judged 0 %", NOT_JUDGED),
            ),
            (
                ComparisonFigures {
                    fire_spread_deg: Some(0.0),
                    ..ComparisonFigures::default()
                },
                row("Mean color spread 0.00\u{b0}", SPREAD),
            ),
        ] {
            assert_eq!(comparison_notes(&figures), [wanted], "{figures:?}");
        }
    }

    /// Fails when the Grading tray (also the Contrast view's figures) gets the sentence
    /// about white paper, or another light does not.
    #[test]
    fn only_another_light_says_where_the_white_paper_lies() {
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            assert_eq!(popover_light_sentence(caption_lighting(preset)), "");
        }
        for label in ["Light Tent", "studio.hdr"] {
            assert_eq!(
                popover_light_sentence(label),
                "In this light 100 % is a sheet of white paper lying where the tray is."
            );
        }
    }

    /// Fails when a form of the caption changes or the two forms are exchanged.
    #[test]
    fn the_caption_has_two_forms() {
        assert_eq!(
            scored_under_caption(GRADING_TRAY, Some(16.0)),
            "Under the grading tray, head shadow 16\u{b0}"
        );
        assert_eq!(
            scored_under_caption("Light Tent", None),
            "Under Light Tent, no head shadow"
        );
    }

    /// Fails when the copied line is made by prefixing the caption (`Scored under:
    /// Under ...`).
    #[test]
    fn the_copied_line_does_not_say_under_twice() {
        assert_eq!(
            scored_under_line(GRADING_TRAY, Some(16.0)),
            "Scored under the grading tray, head shadow 16\u{b0}"
        );
        assert_eq!(
            scored_under_line("Light Tent", None),
            "Scored under Light Tent, no head shadow"
        );
    }

    /// Fails when the suffix drops the material, or an empty name leaves `shown as`.
    #[test]
    fn the_material_suffix_names_the_material() {
        assert_eq!(caption_material_suffix("Ruby"), ", shown as Ruby");
        assert_eq!(caption_material_suffix(""), "");
    }

    /// Fails when a caption calls a lighting by another name, or two presets share one.
    #[test]
    fn a_caption_names_a_lighting_by_its_short_name() {
        assert_eq!(
            caption_lighting(LightingPreset::IsoHemisphere),
            GRADING_TRAY
        );
        assert_eq!(caption_lighting(LightingPreset::Aset), GRADING_TRAY);
        assert_eq!(caption_lighting(LightingPreset::LightTent), "Light Tent");
        // The names under the gallery's tiles, in `LightingPreset::ALL` order.
        assert_eq!(
            LightingPreset::ALL.map(lighting_short_name),
            [
                "Light Tent",
                "Grading Tray",
                "White Tray",
                "Jewelry Shop",
                "Window Daylight",
                "Sky, No Sun",
                "Sky + Sun",
                "D65 Daylight",
                "Incandescent",
                "Incandescent A",
                "Ring Lights",
                "Dark Spotlight",
                "Contrast View",
                "UV 365 nm",
                "UV 395 nm",
            ]
        );
        let names: std::collections::HashSet<&str> = LightingPreset::ALL
            .into_iter()
            .map(lighting_short_name)
            .collect();
        assert_eq!(names.len(), LightingPreset::ALL.len());
    }

    /// Fails when a caption does not follow the facts it is given: a head that is off,
    /// zero or fractional, the Contrast view's label, a map's name or a material that went.
    #[test]
    fn captions_follow_effective_inputs() {
        // Off, zero, not a number and below half a degree write no angle; a fraction goes to
        // the nearest whole degree, a half upward; 23 is no rung of the head ladder.
        for (head, words) in [
            (None, "no head shadow"),
            (Some(0.0), "no head shadow"),
            (Some(f32::NAN), "no head shadow"),
            (Some(0.4), "no head shadow"),
            (Some(12.4), "head shadow 12\u{b0}"),
            (Some(16.5), "head shadow 17\u{b0}"),
            (Some(23.0), "head shadow 23\u{b0}"),
        ] {
            assert_eq!(
                scored_under_caption("Light Tent", head),
                format!("Under Light Tent, {words}"),
                "{head:?}"
            );
            assert_eq!(
                scored_under_line("Light Tent", head),
                format!("Scored under Light Tent, {words}"),
                "{head:?}"
            );
        }
        assert_eq!(
            scored_under_caption(caption_lighting(LightingPreset::Aset), Some(16.0)),
            "Under the grading tray, head shadow 16\u{b0}"
        );

        let map = "photo_studio_loft_hall_with_north_facing_windows_4k.hdr";
        let caption =
            |material: &str| scored_under_caption(map, None) + &caption_material_suffix(material);
        assert_eq!(
            caption("Ruby"),
            "Under photo_studio_loft_hall_with_north_facing_windows_4k.hdr, no head shadow, \
             shown as Ruby"
        );
        assert_eq!(
            caption(""),
            "Under photo_studio_loft_hall_with_north_facing_windows_4k.hdr, no head shadow"
        );
    }

    /// Every optical figure of `row` is that of `rating`, the numbers bit for bit.
    fn assert_row_holds(row: &RowMetrics, rating: &GemOpticalMetrics) {
        assert_eq!(
            [
                row.brilliance_pct,
                row.windowing_pct,
                row.extinction_pct,
                row.fire_index,
                row.scintillation_pct,
            ]
            .map(f32::to_bits),
            [
                rating.brilliance_pct,
                rating.windowing_pct,
                rating.extinction_pct,
                rating.fire_index,
                rating.scintillation_pct,
            ]
            .map(f32::to_bits)
        );
        assert_eq!(row.aset, rating.aset);
        assert_eq!(row.active_energy, rating.active_energy);
        assert_eq!(row.budget, rating.budget);
        assert_eq!(row.appearance, rating.appearance);
        assert_eq!(row.ladder, rating.ladder);
        assert_eq!(
            [
                row.fire_unpaired_pct,
                row.fire_spread_deg,
                row.rock_difference
            ]
            .map(|figure| figure.map(f32::to_bits)),
            [
                rating.fire_unpaired_pct,
                rating.fire_spread_deg,
                rating.rock_difference
            ]
            .map(|figure| figure.map(f32::to_bits))
        );
    }

    /// Fails when a row drops or invents a figure of its table-up rating, with Fire and
    /// Scintillation on and off, without a stone and under ring lights.
    #[test]
    fn direct_and_editor_results_have_real_measurements() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let material = GemMaterial::diamond();
        let pose = |environment| {
            evaluate_gem_optical_metrics_finished(
                stone,
                &material,
                0.0,
                std::f32::consts::FRAC_PI_2,
                environment,
            )
        };
        let row_of =
            |rating: &GemOpticalMetrics| RowMetrics::of_rating(rating, None, 0, true, None);

        let row = row_of(&table_up(stone, &material));
        assert!(row.active_energy.is_some_and(|energy| energy.samples > 0));
        assert!(row.budget.is_some_and(|budget| budget.samples > 0));
        assert!(row.appearance.is_some() && row.ladder.is_some());
        assert!(row.fire_unpaired_pct.is_some());
        assert!(row.fire_spread_deg.is_some());
        assert!(row.rock_difference.is_some());
        assert_row_holds(&row, &pose(canonical_environment()));

        // Without Fire and Scintillation the three comparison figures are absent, the four
        // groups of the pose are not.
        let core = evaluate_gem_optical_metrics_finished_core(
            stone,
            &material,
            0.0,
            std::f32::consts::FRAC_PI_2,
            canonical_environment(),
        );
        let without = row_of(&core);
        assert!(without.active_energy.is_some() && without.budget.is_some());
        assert!(without.appearance.is_some() && without.ladder.is_some());
        assert_eq!(
            (
                without.fire_unpaired_pct,
                without.fire_spread_deg,
                without.rock_difference
            ),
            (None, None, None)
        );
        assert_row_holds(&without, &core);

        let nothing = FinishedStone::polished(StoneGeometry::planes_only(&[]));
        let empty = row_of(&table_up(nothing, &material));
        assert!(empty.active_energy.is_none() && empty.budget.is_none());
        assert!(empty.appearance.is_none() && empty.ladder.is_none());
        assert!(empty.fire_unpaired_pct.is_none() && empty.rock_difference.is_none());

        let ring = row_of(&pose(LightingPreset::RingLights.studio(1.0, 0.85, 0.95)));
        assert!(ring.active_energy.is_some() && ring.budget.is_none());
        assert_ne!(ring.brilliance_pct.to_bits(), row.brilliance_pct.to_bits());
    }
}
