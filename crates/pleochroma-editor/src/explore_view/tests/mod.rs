//! Tests of the Design Paths view data: fixtures built by hand, no run.

mod apply;
mod cards;
mod figures;
mod form;
mod text;

use pleochroma::color::metrics::{PatternFigures, TiltMeans, TiltWindow};
use pleochroma_cut_core::{
    ConstraintTier, CutMeets, Design, PreformSpec, ScheduleMeta,
    explore::{
        BaseSummary, ExploreResult, FamilyTried, Gated, GirdleState, MoveFamily, MoveParams, Path,
        PathFigures, PathId, ScoredOn, ShapeFigures, TableUpFigures, TriedSummary, WeaknessKind,
    },
};

/// The standard round brilliant.
pub(super) fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// Figures with round numbers and no tilt entries.
pub(super) fn figures() -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 85.0,
            fire_index: 1.0,
            scintillation_pct: 50.0,
            windowing_pct: 5.0,
            extinction_pct: 5.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: true,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: 30,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 70.0,
            windowing: 10.0,
            extinction: 5.0,
        },
        tilt_rating_range_deg: 30,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 41,
            tier_count: 9,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// A gated path with no floating tier and a level girdle.
pub(super) fn gated() -> Gated {
    Gated {
        meets: CutMeets {
            tiers: Vec::new(),
            size: 1.0,
            place: Vec::new(),
        },
        floating: Vec::new(),
        girdle: GirdleState::Level,
        table_set_by_size: false,
        outline_changed: false,
        snapped: Vec::new(),
        shape: figures().shape,
        planes_hash: 0,
    }
}

/// The parameters of M1 as its report says: facets in `count_change`, a positive angle.
pub(super) fn culet_params() -> MoveParams {
    let mut params = MoveParams::new(MoveFamily::Culet);
    params.count_change = Some(10);
    params.angle_deg = Some(38.5);
    params.tier_codes = vec!["P4".to_owned()];
    params
}

/// A path of `family` with the given parameters, addressing `kind`, on the fixtures.
pub(super) fn path_of(id: u32, params: MoveParams, kind: WeaknessKind) -> Path {
    Path {
        id: PathId(id),
        parent: None,
        family: params.family,
        chain: vec![params.clone()],
        params,
        design: brilliant(),
        addresses: kind,
        figures: figures(),
        base_figures: figures(),
        gated: gated(),
        utility: 0.5,
        costs: Vec::new(),
    }
}

/// A result of `paths` whose tried summary lists `families`.
pub(super) fn result_of(paths: Vec<Path>, families: Vec<FamilyTried>) -> ExploreResult {
    ExploreResult {
        base: BaseSummary {
            figures: figures(),
            floating: Vec::new(),
            girdle: GirdleState::Level,
            tier_count: 9,
            facet_count: 41,
        },
        weaknesses: Vec::new(),
        paths,
        tried: TriedSummary { families },
        stopped_early: false,
        model_version: 1,
        tilt_rating_range_deg: 30,
        scored_on: ScoredOn::ThisComputer,
    }
}
