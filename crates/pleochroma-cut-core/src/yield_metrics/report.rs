//! [`YieldReport`] and [`Design::yield_report`], the one entry point that
//! ties [`super::scale`]'s figures and [`super::fit::exceeds_preform`]
//! together against a design's current, already-solved state.

use super::{
    fit::{PreformFit, exceeds_preform_with, finished_metrics},
    scale::{carat_weight, mm_per_unit, volume_mm3, volumetric_yield},
};
use crate::{
    design::Design,
    material::{BuiltinMaterials, MaterialLookup, SpecificGravitySource},
};
use pleochroma::{
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{SolidMetrics, measure_solid},
    },
    render_setup::anchor_width_of,
};

/// Every figure for one already-[`Design::solve`]'d design, bundled for a
/// caller (the editor UI) that wants them all at once -- see [`Design::yield_report`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct YieldReport {
    /// [`super::scale::volumetric_yield`] of finished volume over preform volume.
    /// `None` only when the design isn't currently a closed solid, or the preform
    /// itself fails to measure (never `None` because of a missing mm scale or
    /// material -- see the parent module's doc comment).
    pub volumetric_yield: Option<f64>,
    /// [`super::scale::mm_per_unit`]'s scale factor, when
    /// [`Design::girdle_diameter_mm`] is set and the design measures. `None`
    /// otherwise -- and whenever this is `None`, `finished_volume_mm3`/
    /// `carat_weight` below are too (both depend on it).
    ///
    /// The denominator is the FINISHED SOLID's own rotating-caliper width
    /// ([`pleochroma::render_setup::anchor_width_of`]), not the width at the girdle band; it
    /// does not change when the design is turned about its vertical axis. A stone that does not reach its
    /// preform's side walls (only a table cut so far, say) still measures the
    /// preform's width, because the surviving wall is part of the solid. The scale is
    /// anchored to that width, so carat weight is understated by
    /// `(girdle width / preform width)^3` for such a stone. See
    /// [`Design::girdle_diameter_mm`].
    pub mm_per_unit: Option<f64>,
    /// The finished solid's own volume, converted to real mm^3 via `mm_per_unit`.
    pub finished_volume_mm3: Option<f64>,
    /// The specific gravity used for the carat estimate. Call
    /// [`Design::yield_report_with_source`] to obtain its source alongside this report.
    pub specific_gravity_used: Option<f64>,
    /// [`super::scale::carat_weight`] of `finished_volume_mm3` at
    /// `specific_gravity_used`. `None` whenever either input is `None`.
    pub carat_weight: Option<f64>,
    /// [`super::fit::exceeds_preform`]'s finding, when the design's own facet planes (preform
    /// aside) form a real solid that is bigger than the stated rough. `None` means
    /// "no fit problem detected" -- either it genuinely fits, or (the common case)
    /// the facets alone don't close into a solid at all, see that function's own doc
    /// comment.
    pub preform_fit: Option<PreformFit>,
}

impl Design {
    /// Every figure (volumetric yield, mm-anchored carat weight, and the
    /// preform-fit check) for this design's current state, computed from `solved` --
    /// an already-[`Self::solve`]'d (or [`Self::resolve_dirty`]'d) mast list -- rather
    /// than forcing a second solve. Same reasoning, and the same alignment contract,
    /// as [`crate::manufacturability::check_manufacturability`]'s own `solved`
    /// parameter: a real meet-derived design costs seconds to solve, and an editor
    /// that already has a `Vec<SolvedTier>` from its own "Solve" action should never
    /// pay that cost twice just to show a yield figure.
    ///
    /// Built-ins only: `specific_gravity_used` comes from
    /// [`crate::material::MaterialSelection::effective_specific_gravity`], which
    /// cannot see a CUSTOM catalogue material's own recorded SG. See
    /// [`Self::yield_report_with`] for a catalogue-aware version -- the same
    /// "built-ins-only vs. catalogue-aware" split as [`Self::effective_refractive_index`]/
    /// [`Self::effective_refractive_index_with`].
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::planes_from_solved`]: `solved` must have
    /// one entry per tier `self` currently has, in the same order.
    #[must_use]
    pub fn yield_report(&self, solved: &[SolvedTier]) -> YieldReport {
        self.yield_report_with(solved, &BuiltinMaterials)
    }

    /// The millimetres per design unit alone: [`Self::girdle_diameter_mm`] over the solved
    /// stone's own rotating-caliper width, the `mm_per_unit` of [`Self::yield_report`] without the
    /// rest of the report (no rough measured, no fit check). `None` without a girdle
    /// width, or when the stone does not measure or has no usable width.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`]/[`Self::planes_from_solved`].
    #[must_use]
    pub fn mm_per_unit_from_solved(&self, solved: &[SolvedTier]) -> Option<f64> {
        let girdle_diameter_mm = self.girdle_diameter_mm?;
        let finished = finished_metrics(self, solved)?;
        mm_per_unit(girdle_diameter_mm, anchor_width_of(&finished)?)
    }

    /// The finished stone's volume in cubic millimeters alone: the `finished_volume_mm3` of
    /// [`Self::yield_report`] without the rest of the report (no rough measured, no fit check).
    /// `None` without a girdle width, or when the stone does not measure or has no usable
    /// width. The volume does not depend on any material data.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`]/[`Self::planes_from_solved`].
    #[must_use]
    pub fn finished_volume_mm3_from_solved(&self, solved: &[SolvedTier]) -> Option<f64> {
        let finished = finished_metrics(self, solved)?;
        let scale = mm_per_unit(self.girdle_diameter_mm?, anchor_width_of(&finished)?)?;
        Some(volume_mm3(finished.volume, scale))
    }

    /// Like [`Self::yield_report`], but resolves `self.material`'s specific gravity
    /// through `catalogue` (see [`crate::material::MaterialLookup::specific_gravity`])
    /// instead of only this crate's own built-in table, so a CUSTOM catalogue
    /// material's authored SG reaches the carat-weight estimate too. A usable
    /// per-design override still takes precedence. The other figures are independent
    /// of material data.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`]/[`Self::planes_from_solved`].
    #[must_use]
    pub fn yield_report_with(
        &self,
        solved: &[SolvedTier],
        catalogue: &dyn MaterialLookup,
    ) -> YieldReport {
        self.yield_report_with_source(solved, catalogue).0
    }

    /// Computes [`Self::yield_report_with`] and the source of its specific gravity
    /// in a single lookup. The source is absent exactly when the figure is absent.
    /// Keeping it alongside the report preserves the serialized report format.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`].
    #[must_use]
    pub fn yield_report_with_source(
        &self,
        solved: &[SolvedTier],
        catalogue: &dyn MaterialLookup,
    ) -> (YieldReport, Option<SpecificGravitySource>) {
        let (specific_gravity, source) = self
            .material
            .effective_specific_gravity_source_with(catalogue)
            .unzip();
        (self.yield_report_at(solved, specific_gravity), source)
    }

    /// [`Self::yield_report`] weighed at `specific_gravity`.
    ///
    /// The caller has already resolved the figure (the design's override and material, or those
    /// of another material the stone is rated in). `None` leaves the carat estimate empty.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`].
    #[must_use]
    pub fn yield_report_at(
        &self,
        solved: &[SolvedTier],
        specific_gravity: Option<f64>,
    ) -> YieldReport {
        let finished = finished_metrics(self, solved);
        // The rough is measured once; the fit check reads the same figures.
        let preform = measure_solid(&self.preform.planes());

        let vol_yield = match (&finished, &preform) {
            (Some(f), Some(p)) => volumetric_yield(f.volume, p.volume),
            _ => None,
        };

        let figures = self.scale_figures(finished.as_ref(), specific_gravity);

        YieldReport {
            volumetric_yield: vol_yield,
            mm_per_unit: figures.mm_per_unit,
            finished_volume_mm3: figures.finished_volume_mm3,
            specific_gravity_used: specific_gravity,
            carat_weight: figures.carat_weight,
            preform_fit: exceeds_preform_with(self, solved, preform.as_ref()),
        }
    }

    /// The millimetres per design unit and the carat estimate alone: the `mm_per_unit` and
    /// `carat_weight` of [`Self::yield_report_with`] without the rest of the report.
    ///
    /// The finished stone is measured once. The rough is not measured and no fit check runs, so
    /// a caller that prints only these two figures (the cutting sheet) does not pay for the
    /// others. Both are `None` without a girdle width or when the stone does not measure;
    /// the carat estimate is also `None` without a specific gravity.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::yield_report`]/[`Self::planes_from_solved`].
    #[must_use]
    pub fn scale_and_carat_from_solved(
        &self,
        solved: &[SolvedTier],
        catalogue: &dyn MaterialLookup,
    ) -> (Option<f64>, Option<f64>) {
        let finished = finished_metrics(self, solved);
        self.scale_and_carat_from_metrics(finished.as_ref(), catalogue)
    }

    /// Scale and carat estimate for a caller that has measured the finished stone.
    /// A missing measure stays missing, including after a refused carve.
    pub(crate) fn scale_and_carat_from_metrics(
        &self,
        finished: Option<&SolidMetrics>,
        catalogue: &dyn MaterialLookup,
    ) -> (Option<f64>, Option<f64>) {
        let specific_gravity = self.material.effective_specific_gravity_with(catalogue);
        let figures = self.scale_figures(finished, specific_gravity);
        (figures.mm_per_unit, figures.carat_weight)
    }

    /// The figures that follow from the finished stone's measure and the girdle width: the
    /// one place [`Self::yield_report_with`] and [`Self::scale_and_carat_from_solved`] compute
    /// them, so the two cannot drift.
    fn scale_figures(
        &self,
        finished: Option<&SolidMetrics>,
        specific_gravity: Option<f64>,
    ) -> ScaleFigures {
        let mm_per_unit = match (self.girdle_diameter_mm, finished) {
            (Some(mm), Some(f)) => anchor_width_of(f).and_then(|width| mm_per_unit(mm, width)),
            _ => None,
        };
        let finished_volume_mm3 = match (finished, mm_per_unit) {
            (Some(f), Some(scale)) => Some(volume_mm3(f.volume, scale)),
            _ => None,
        };
        let carat_weight = match (finished_volume_mm3, specific_gravity) {
            (Some(v), Some(sg)) => Some(carat_weight(v, sg)),
            _ => None,
        };
        ScaleFigures {
            mm_per_unit,
            finished_volume_mm3,
            carat_weight,
        }
    }
}

/// The mm-anchored figures of one finished stone (see `Design::scale_figures`).
struct ScaleFigures {
    mm_per_unit: Option<f64>,
    finished_volume_mm3: Option<f64>,
    carat_weight: Option<f64>,
}

#[cfg(test)]
mod yield_report_with_tests {
    use super::*;
    use crate::{
        design::ConstraintTier,
        material::{BuiltinMaterials, MaterialSelection},
        preform::PreformSpec,
    };
    use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};

    struct CustomOnlyLookup;
    impl MaterialLookup for CustomOnlyLookup {
        fn lookup(&self, name: &str) -> Option<GemMaterial> {
            GemMaterial::by_name(name)
        }

        fn specific_gravity(&self, name: &str) -> Option<f64> {
            (name == "My Garnet").then_some(3.90)
        }
    }

    /// A design that closes to a real, measurable solid -- the same minimal
    /// block-preform-plus-one-anchored-tier shape as `yield_metrics::tests`' own
    /// `box_design` (not reusable directly: that helper is private to that sibling
    /// test module), just enough geometry for `carat_weight`/`specific_gravity_used`
    /// to be `Some` rather than `None` so the two methods under test can actually be
    /// told apart.
    fn solvable_design(material: MaterialSelection) -> Design {
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers.push(ConstraintTier {
            angle_deg: 0.0,
            name: "T".to_string(),
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        design.girdle_diameter_mm = Some(8.0);
        design.material = material;
        design
    }

    #[test]
    fn the_yield_report_resolves_the_figure_and_source_once() {
        #[derive(Default)]
        struct CountingLookup(std::cell::Cell<usize>);

        impl MaterialLookup for CountingLookup {
            fn lookup(&self, name: &str) -> Option<GemMaterial> {
                CustomOnlyLookup.lookup(name)
            }

            fn specific_gravity(&self, name: &str) -> Option<f64> {
                self.0.set(self.0.get() + 1);
                CustomOnlyLookup.specific_gravity(name)
            }
        }

        let mut design = solvable_design(MaterialSelection {
            name: Some("My Garnet".to_string()),
            specific_gravity_override: Some(0.0),
            ..MaterialSelection::none()
        });
        let solved = design.solve().expect("single anchored tier must solve");
        let catalogue = CountingLookup::default();
        let (report, source) = design.yield_report_with_source(&solved, &catalogue);
        assert_eq!(catalogue.0.get(), 1);
        assert_eq!(source, Some(SpecificGravitySource::Material));
        assert_eq!(report.specific_gravity_used, Some(3.9));
        assert!(report.carat_weight.is_some());
        assert_eq!(report, design.yield_report_with(&solved, &CustomOnlyLookup));
        assert_eq!(
            design.yield_report_with_source(&solved, &BuiltinMaterials),
            (design.yield_report(&solved), None)
        );

        design.material.specific_gravity_override = Some(3.9);
        let (overridden, source) = design.yield_report_with_source(&solved, &catalogue);
        assert_eq!(catalogue.0.get(), 1, "an override bypasses the catalogue");
        assert_eq!(source, Some(SpecificGravitySource::Override));
        assert_eq!(overridden, report);
    }

    /// [`Design::yield_report_with`] must match the built-ins-only
    /// [`Design::yield_report`] when the catalogue is [`BuiltinMaterials`] -- the
    /// same equivalence [`crate::material`]'s own
    /// `effective_specific_gravity_with_matches_built_ins_only_path` test pins for
    /// the method this wraps.
    #[test]
    fn yield_report_with_matches_yield_report_against_builtin_materials() {
        let design = solvable_design(MaterialSelection {
            name: Some("Diamond".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        });
        let solved = design.solve().expect("single anchored tier must solve");
        let plain = design.yield_report(&solved);
        let with_builtins = design.yield_report_with(&solved, &BuiltinMaterials);
        assert_eq!(plain, with_builtins);
    }

    /// The end-to-end round trip this covers: a design selecting a
    /// CUSTOM material by name (one [`BuiltinMaterials`] has never heard of) gets an
    /// empty carat estimate from [`Design::yield_report`], but a real one from
    /// [`Design::yield_report_with`] once a catalogue that knows that material's SG
    /// is supplied. The catalogue mirrors the app's lookup (`gui::editor::material_lookup`,
    /// not reachable from this crate), as a minimal in-test `MaterialLookup`.
    #[test]
    fn yield_report_with_resolves_a_custom_materials_sg_that_yield_report_cannot() {
        let design = solvable_design(MaterialSelection {
            name: Some("My Garnet".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        });
        let solved = design.solve().expect("single anchored tier must solve");

        let plain = design.yield_report(&solved);
        assert_eq!(
            plain.specific_gravity_used, None,
            "built-ins-only path: no 'Garnet' preset exists, see crate::material's own doc comment"
        );
        assert_eq!(plain.carat_weight, None);

        let with_catalogue = design.yield_report_with(&solved, &CustomOnlyLookup);
        assert_eq!(with_catalogue.specific_gravity_used, Some(3.90));
        assert!(with_catalogue.carat_weight.is_some());
        // Every other figure is unaffected by which specific-gravity path was taken.
        assert_eq!(with_catalogue.volumetric_yield, plain.volumetric_yield);
        assert_eq!(with_catalogue.mm_per_unit, plain.mm_per_unit);
        assert_eq!(
            with_catalogue.finished_volume_mm3,
            plain.finished_volume_mm3
        );
        assert_eq!(with_catalogue.preform_fit, plain.preform_fit);
    }

    /// A per-design override still wins over the catalogue, exactly as it wins over
    /// the built-ins-only table in [`Design::yield_report`].
    #[test]
    fn yield_report_with_override_wins_over_the_catalogue() {
        let design = solvable_design(MaterialSelection {
            name: Some("My Garnet".to_string()),
            specific_gravity_override: Some(4.10),
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        });
        let solved = design.solve().expect("single anchored tier must solve");
        let report = design.yield_report_with(&solved, &CustomOnlyLookup);
        assert_eq!(report.specific_gravity_used, Some(4.10));
    }
}
