//! The optical numbers the Retarget dialog shows under the table.
//!
//! Three columns, so the cutter can see what the material change does and what the retarget
//! wins back:
//!
//! 1. the current design in its current material,
//! 2. the current design, unchanged, in the target material,
//! 3. the retargeted design in the target material.
//!
//! Each column is windowing, brilliance and extinction in percent, from one table-up view
//! rated by the pose figures of `pleochroma::color::metrics` under the grading tray. A full
//! tilt sweep uses a different set of viewing directions.
//!
//! A column measures the stone as the render shows it: concave tools cut out, and frosted
//! facets and a frosted girdle scattering the light. A design without either gives the
//! polished flat figures, bit for bit.

use super::validity::StoneAnalysis;
use crate::material_lookup::StoneMaterial;
use glam::DVec3;
use pleochroma::{
    color::metrics::{
        FinishedStone, GemOpticalMetrics, evaluate_gem_optical_metrics_finished_core,
        evaluate_gem_optical_metrics_finished_core_while,
    },
    geometry::{
        StoneGeometry,
        stone_metrics::{SolidStatus, build_solid_mesh_and_measure},
        tool::ToolPrimitive,
    },
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, camera::FACE_UP_PITCH},
    },
};
use pleochroma_cut_core::Design;

/// What shows when a number is not available.
pub const NOT_AVAILABLE: &str = "n/a";

/// One column of the metrics table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetricColumn {
    /// Share of the face that is a window, which is looked straight through, in percent.
    pub windowing_pct: f32,
    /// Light that comes back through the stone to the eye with the table facing up, in
    /// percent.
    pub brilliance_pct: f32,
    /// Share of the face that reads dark and is no window, in percent.
    pub extinction_pct: f32,
    /// The part of [`Self::extinction_pct`] that shows the viewer's own shadow; `None` when
    /// the measurement does not say which part that is.
    pub extinct_by_head_pct: Option<f32>,
}

/// The three columns; each is `None` when it could not be measured.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RetargetMetrics {
    /// The current design in its current material, when available.
    pub current_in_current: Option<MetricColumn>,
    /// The current design, unchanged, in the target material.
    pub current_in_target: Option<MetricColumn>,
    /// The retargeted design in the target material.
    pub retargeted_in_target: Option<MetricColumn>,
}

/// Only original analyses carry this memo. Clones share it, so compare the actual
/// prepared geometry too, even if a caller has changed public analysis fields.
/// The authored design (including width and orientation) was checked by
/// `prepare_rating`. Lighting and fidelity are fixed in `measure_column_finished`.
#[derive(Debug, Default)]
pub(super) struct OriginalColumns {
    planes: Vec<pleochroma::geometry::GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
    entries: Vec<(StoneMaterial, Option<MetricColumn>)>,
}

impl OriginalColumns {
    pub(super) fn measure(
        &mut self,
        stone: FinishedStone<'_>,
        design: &Design,
        current: Option<&StoneMaterial>,
        target: &StoneMaterial,
    ) -> RetargetMetrics {
        let geometry = stone.geometry();
        if self.planes != geometry.planes
            || self.tools != geometry.tools
            || self.finishes != stone.finishes()
        {
            self.entries.clear();
            self.planes = geometry.planes.to_vec();
            self.tools = geometry.tools.to_vec();
            self.finishes = stone.finishes().to_vec();
        }
        // Keep at most the two requested materials. Protect both hits before
        // inserting either miss, even when the roles swap or coincide.
        self.entries
            .retain(|(key, _)| Some(key) == current || key == target);
        let mut column = |material: &StoneMaterial| {
            if let Some((_, value)) = self.entries.iter().find(|(key, _)| key == material) {
                return *value;
            }
            let value = measure_material_column(stone, design, material);
            self.entries.push((material.clone(), value));
            value
        };
        RetargetMetrics {
            current_in_current: current.and_then(&mut column),
            current_in_target: column(target),
            retargeted_in_target: None,
        }
    }
}

/// Measures one column for the flat `planes` in `gem` under the grading tray.
///
/// Each plane is `(normal, offset)`, the design's own convention. Supply a gem already oriented and
/// sized for these planes. Empty or untraceable geometry has no column.
#[must_use]
pub fn measure_column(planes: &[(DVec3, f64)], gem: &GemMaterial) -> Option<MetricColumn> {
    measure_column_with_tools(planes, &[], gem)
}

/// [`measure_column`] for the stone `analysis` describes: concave tools cut out of it and
/// its frosted facets and girdle ([`StoneAnalysis::finishes`]) scattering the light.
///
/// Supply a gem already oriented and sized for this analysis alone.
/// A missing design, inconsistent geometry or a failed tool placement has no column.
/// A flat, polished design gives [`measure_column`] of the analysis' planes, bit for bit.
#[must_use]
pub fn measure_analysis_column(
    analysis: &StoneAnalysis,
    gem: &GemMaterial,
) -> Option<MetricColumn> {
    let stone = analysis.prepare_rating(analysis.authored()?).ok()?;
    measure_column_finished(stone.finished(), gem)
}

/// [`measure_column`] with the concave `tools` cut out of `planes` and every facet polished.
/// Supply a gem already oriented and sized for these planes.
#[must_use]
pub fn measure_column_with_tools(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    gem: &GemMaterial,
) -> Option<MetricColumn> {
    measure_column_with_finishes(planes, tools, &[], gem)
}

/// [`measure_column_with_tools`] with the facet `finishes`.
///
/// `finishes[i]` is plane `i`'s finish, missing entries are polished. The planes must enclose a solid and fit the tracer.
/// Supply a gem already oriented and sized for these planes.
/// A failed carve or one that leaves no measurable volume has no column.
#[must_use]
pub fn measure_column_with_finishes(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    finishes: &[FacetFinish],
    gem: &GemMaterial,
) -> Option<MetricColumn> {
    column_with_finishes(planes, tools, finishes, gem, || false, measure_column_finished)
}

/// Measures the same column as [`measure_column_with_finishes`]. A cancelled measurement
/// yields no column. Callers discarding a job should check their cancellation signal.
#[must_use]
pub fn measure_column_with_finishes_while(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    finishes: &[FacetFinish],
    gem: &GemMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<MetricColumn> {
    column_with_finishes(planes, tools, finishes, gem, cancelled, |stone, gem| {
        let metrics = evaluate_gem_optical_metrics_finished_core_while(
            stone,
            gem,
            (0.0, FACE_UP_PITCH),
            crate::rating::rating_environment(),
            cancelled,
        )?;
        column_of(&metrics)
    })
}

fn column_with_finishes(
    planes: &[(DVec3, f64)],
    tools: &[ToolPrimitive],
    finishes: &[FacetFinish],
    gem: &GemMaterial,
    cancelled: impl Fn() -> bool,
    measure: impl FnOnce(FinishedStone<'_>, &GemMaterial) -> Option<MetricColumn>,
) -> Option<MetricColumn> {
    if cancelled() || planes.is_empty() {
        return None;
    }
    let gpu = crate::solve_policy::gpu_planes(planes)?;
    let (SolidStatus::Closed(_), Some(flat)) = build_solid_mesh_and_measure(planes) else {
        return None;
    };
    if cancelled() {
        return None;
    }
    crate::rating::finished_metrics(flat, planes, tools).ok()?;
    if cancelled() {
        return None;
    }
    measure(
        FinishedStone::new(
            StoneGeometry {
                planes: &gpu,
                tools,
            },
            finishes,
        ),
        gem,
    )
}

/// Apply the selected material's own overrides at the design's girdle width
/// and orientation. The same planes determine absorption and the traced paths.
#[must_use]
pub(super) fn measure_material_column(
    stone: FinishedStone<'_>,
    design: &Design,
    material: &StoneMaterial,
) -> Option<MetricColumn> {
    let gem = material.rated(design, stone.geometry().planes);
    measure_column_finished(stone, &gem)
}

/// One column of an already built stone in the tracer's own format: the planes, tools and
/// facet finishes of `stone`, measured in `gem` under the grading tray at the table-up pose.
///
/// Callers supply checked geometry with resolved tools and positive volume,
/// and a gem already oriented and sized for these exact planes.
/// The other `measure_column*` functions build the GPU planes and call this. Without a
/// frosted facet in `stone.finishes` it is the polished column, bit for bit.
/// `None` when the view gave no complete measurement: no figure stands in for it.
#[must_use]
pub(crate) fn measure_column_finished(
    stone: FinishedStone<'_>,
    gem: &GemMaterial,
) -> Option<MetricColumn> {
    #[cfg(test)]
    reference::record_column(stone, gem);
    column_of(&evaluate_gem_optical_metrics_finished_core(
        stone,
        gem,
        0.0,
        FACE_UP_PITCH,
        crate::rating::rating_environment(),
    ))
}

/// The column of one measured view. All four values come from that one result.
fn column_of(metrics: &GemOpticalMetrics) -> Option<MetricColumn> {
    metrics.measured.then(|| MetricColumn {
        windowing_pct: metrics.windowing_pct,
        brilliance_pct: metrics.brilliance_pct,
        extinction_pct: metrics.extinction_pct,
        extinct_by_head_pct: metrics.appearance.map(|areas| areas.extinct_by_head_pct),
    })
}

fn cell(column: Option<MetricColumn>, pick: fn(MetricColumn) -> f32) -> String {
    column.map_or_else(
        || NOT_AVAILABLE.to_string(),
        |column| format!("{:.1} %", pick(column)),
    )
}

impl RetargetMetrics {
    /// The nine table cells, row by row (windowing, brilliance, extinction), each row in the
    /// column order of this struct's fields.
    #[must_use]
    pub fn cells(&self) -> Vec<String> {
        let columns = [
            self.current_in_current,
            self.current_in_target,
            self.retargeted_in_target,
        ];
        let rows: [fn(MetricColumn) -> f32; 3] = [
            |column| column.windowing_pct,
            |column| column.brilliance_pct,
            |column| column.extinction_pct,
        ];
        rows.iter()
            .flat_map(|&pick| columns.iter().map(move |&column| cell(column, pick)))
            .collect()
    }

    /// `true` when at least one column was measured.
    #[must_use]
    pub const fn any(&self) -> bool {
        self.current_in_current.is_some()
            || self.current_in_target.is_some()
            || self.retargeted_in_target.is_some()
    }
}

#[cfg(test)]
pub(crate) mod reference {
    use super::*;
    use pleochroma::{
        color::metrics::{
            CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, FACE_GRID, Head, MetricsWanted,
            SCREEN_GRID, Sky, canonical_environment, evaluate_pose_figures, metric_sky,
        },
        optics::LightingPreset,
    };
    use pleochroma_cut_core::CANONICAL_LIGHTING_PRESET;
    use std::cell::Cell;

    type Trace = (Vec<pleochroma::geometry::GpuFacetPlane>, GemMaterial);

    thread_local! {
        static COLUMNS: Cell<usize> = const { Cell::new(0) };
        static TRACES: Cell<Option<Vec<Trace>>> = const { Cell::new(None) };
    }

    pub(super) fn record_column(stone: FinishedStone<'_>, gem: &GemMaterial) {
        COLUMNS.set(COLUMNS.get() + 1);
        if let Some(mut traces) = TRACES.take() {
            traces.push((stone.geometry().planes.to_vec(), gem.clone()));
            TRACES.set(Some(traces));
        }
    }

    /// Capture the evaluator's inputs, independent of the memo and its hit decisions.
    pub fn trace_columns<T>(run: impl FnOnce() -> T) -> (T, Vec<Trace>) {
        assert!(TRACES.replace(Some(Vec::new())).is_none());
        let result = run();
        (result, TRACES.take().expect("recording this check"))
    }

    pub fn count_columns<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = COLUMNS.get();
        let result = run();
        (result, COLUMNS.get() - before)
    }

    /// Build the finished stone directly from the authored design, independently of Retarget.
    pub fn column_under(
        design: &Design,
        gem: &GemMaterial,
        lighting: LightingPreset,
    ) -> MetricColumn {
        column_on(design, gem, lighting, FACE_GRID)
    }

    fn column_on(
        design: &Design,
        gem: &GemMaterial,
        lit: LightingPreset,
        grid: u16,
    ) -> MetricColumn {
        let solved = design.solve().expect("the reference stone solves");
        let gpu = crate::solve_policy::design_to_gpu_planes_from_solved(design, &solved);
        assert_ne!(gpu, [] as [pleochroma::geometry::GpuFacetPlane; 0]);
        let (tools, _) = design
            .concave_tools_from_planes(&design.planes_from_solved(&solved))
            .expect("the reference tools resolve");
        let finishes = design.facet_finishes_from_solved(&solved, &gpu);
        let stone = FinishedStone::new(
            StoneGeometry {
                planes: &gpu,
                tools: &tools,
            },
            &finishes,
        );
        let (sky, head) = metric_sky(&lit.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH))
            .expect("white paper is lit");
        let value = table_up_pose(stone, gem, &sky, head, grid);
        assert!(value.measured, "the reference stone is measured");
        MetricColumn {
            windowing_pct: value.windowing_pct,
            brilliance_pct: value.brilliance_pct,
            extinction_pct: value.extinction_pct,
            extinct_by_head_pct: value.appearance.map(|areas| areas.extinct_by_head_pct),
        }
    }

    /// The table-up view through the pose entry point, apart from the column's own call.
    fn table_up_pose(
        stone: FinishedStone<'_>,
        gem: &GemMaterial,
        sky: &Sky,
        head: Head,
        grid: u16,
    ) -> GemOpticalMetrics {
        evaluate_pose_figures(
            stone,
            gem,
            (0.0, std::f32::consts::FRAC_PI_2),
            grid,
            sky,
            head,
            MetricsWanted::CONSUMED_ONLY,
        )
        .into_display()
    }

    /// Reference measurement with a gem already oriented and sized for this design.
    pub fn canonical_column(design: &Design, gem: &GemMaterial) -> MetricColumn {
        column_under(design, gem, CANONICAL_LIGHTING_PRESET)
    }

    /// Fails when a column is not the face-grid rating of the finished stone, on a frosted
    /// and on a concave design.
    #[test]
    fn the_canonical_column_is_a_face_grid_rating() {
        use pleochroma_cut_core::{ConstraintTier, Edit, PreformSpec, ScheduleMeta, TierFrosting};
        let gem = GemMaterial::diamond();
        let mut frosted = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let frosting = Some(TierFrosting::Tier);
        frosted
            .apply_edit(Edit::SetTierFrosting { index: 5, frosting })
            .expect("the pavilion main exists");
        for design in [frosted, Design::concave_fixture()] {
            let analysis = crate::retarget::validity::analyze(&design, false).expect("closes");
            let column = measure_analysis_column(&analysis, &gem).expect("a measured column");
            let lit = CANONICAL_LIGHTING_PRESET;
            assert_eq!(column, canonical_column(&design, &gem));
            assert_ne!(
                column,
                column_on(&design, &gem, lit, SCREEN_GRID),
                "premise"
            );
        }
    }

    /// Fails when the column takes its head share from anywhere but the appearance of
    /// its own view, or writes zero where a view has no appearance.
    #[test]
    fn the_column_carries_the_head_share_of_its_pose() {
        use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let gem = GemMaterial::diamond();
        let solved = design.solve().expect("every tier is pinned");
        let planes = design.planes_from_solved(&solved);
        let gpu = crate::solve_policy::gpu_planes(&planes).expect("usable planes");
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&gpu));
        let (sky, head) = metric_sky(&canonical_environment()).expect("white paper is lit");
        let mut pose = table_up_pose(stone, &gem, &sky, head, FACE_GRID);
        let areas = pose.appearance.expect("a measured face has areas");
        // Without a dark cell under the head the comparison below would say nothing.
        assert!(areas.extinct_by_head_pct > 0.0, "{areas:?}");

        let column = measure_column(&planes, &gem).expect("a closed brilliant");
        assert_eq!(
            column.extinct_by_head_pct.map(f32::to_bits),
            Some(areas.extinct_by_head_pct.to_bits())
        );
        assert_eq!(column.extinction_pct.to_bits(), areas.extinct_pct.to_bits());
        assert_eq!(column.windowing_pct.to_bits(), areas.window_pct.to_bits());
        assert_eq!(
            column.brilliance_pct.to_bits(),
            pose.brilliance_pct.to_bits()
        );

        // A view without areas, as the old figures give it: the total stays, the cause is
        // unknown and not zero.
        pose.appearance = None;
        let without = column_of(&pose).expect("still measured");
        assert_eq!(without.extinct_by_head_pct, None);
        assert_eq!(
            without.extinction_pct.to_bits(),
            pose.extinction_pct.to_bits()
        );
        pose.measured = false;
        assert_eq!(column_of(&pose), None);
    }
}

#[cfg(test)]
mod tests;
