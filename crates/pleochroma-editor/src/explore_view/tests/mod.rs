//! Tests of the Design Paths view data: fixtures built by hand, plus one single-lane engine run
//! on them for the session's run call.

mod apply;
mod cards;
mod figures;
mod form;
mod session;
mod text;

use pleochroma::color::metrics::{
    AsetAreaShares, AxisProfile, PatternFigures, RegionFigures, TiltMeans, TiltWindow,
};
use pleochroma_cut_core::{
    ConstraintTier, CutMeets, Design, PreformSpec, ScheduleMeta,
    explore::{
        BaseSummary, EXPLORE_MODEL_VERSION, ExploreResult, FamilyTried, Gated, GirdleState,
        MoveFamily, MoveParams, Path, PathFigures, PathId, PathStep, ScoredOn, ShapeFigures,
        TableUpFigures, TriedSummary, WeaknessKind,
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
pub fn figures() -> PathFigures {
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
            measured: true,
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

/// Figures of a complete measured full observation: [`figures`] with the ASET shares, the
/// pattern figures and the four measured tilt axes a path of a real run carries.
pub(super) fn measured_figures() -> PathFigures {
    let mut figures = figures();
    figures.table_up.aset = Some(AsetAreaShares {
        red_pct: 80.0,
        green_pct: 10.0,
        blue_pct: 5.0,
        leak_pct: 5.0,
        lost_pct: 0.0,
        contrast: 3.0,
    });
    let region = RegionFigures {
        lit_pct: 60.0,
        observer_pct: 25.0,
        dark_pct: 15.0,
        zone_pct: [50.0, 30.0, 20.0],
        zone_evenness: 0.5,
        static_pct: 50.0,
        flip_pct: 10.0,
        grain_pct: 5.0,
        edge_pct: 30.0,
        direction_spread_deg: 10.0,
        virtual_facets: 4,
        overhead_contrast: 10.0,
    };
    figures.pattern = PatternFigures {
        center: region,
        mid: region,
        rim: region,
        face: region,
    };
    figures.pattern_second_grid = figures.pattern;
    let axis = AxisProfile {
        brilliance: [70.0; 181],
        extinction: [5.0; 181],
        windowing: [10.0; 181],
        measured: true,
        extras: None,
    };
    figures.tilt.axes = vec![axis; 4];
    figures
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
        steps: vec![PathStep {
            family: params.family,
            params: params.clone(),
            design: brilliant(),
            utility: 0.5,
            full_figures: true,
            figures: Some(figures()),
        }],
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

/// The brilliant with its Crown Main at `angle_deg`.
pub(super) fn crown_at(angle_deg: f64) -> Design {
    let mut design = brilliant();
    design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the brilliant has a Crown Main")
        .angle_deg = angle_deg;
    design
}

/// The parameters of a table made 15 % smaller: "smaller table".
pub(super) fn smaller_table_params() -> MoveParams {
    let mut params = MoveParams::new(MoveFamily::Table);
    params.amount = Some(-15.0);
    params
}

/// The parameters of a pavilion made 6 % deeper: "deeper pavilion".
pub(super) fn deeper_pavilion_params() -> MoveParams {
    let mut params = MoveParams::new(MoveFamily::Pavilion);
    params.amount = Some(1.06);
    params
}

/// A path of three steps (culet facets, smaller table, deeper pavilion) addressing static.
///
/// The designs after the steps are the brilliant, then its Crown Main at 37° and at 38°; the path's
/// own design is the last. Every step has the fixture figures.
pub(super) fn steps_path() -> Path {
    let moves = [
        culet_params(),
        smaller_table_params(),
        deeper_pavilion_params(),
    ];
    let designs = [brilliant(), crown_at(37.0), crown_at(38.0)];
    let mut path = path_of(7, deeper_pavilion_params(), WeaknessKind::Static);
    path.chain = moves.to_vec();
    path.steps = moves
        .iter()
        .zip(designs.iter())
        .map(|(params, design)| PathStep {
            family: params.family,
            params: params.clone(),
            design: design.clone(),
            utility: 0.5,
            full_figures: true,
            figures: Some(figures()),
        })
        .collect();
    path.design = crown_at(38.0);
    path
}

/// A result of `paths` whose tried summary lists `families`.
pub(super) fn result_of(paths: Vec<Path>, families: Vec<FamilyTried>) -> ExploreResult {
    ExploreResult {
        observations: pleochroma_cut_core::explore::ExploreObservations {
            base: pleochroma::observation::ObservationStatus::Measured,
            finalist_batches: Vec::new(),
        },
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
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        scored_on: ScoredOn::ThisComputer,
    }
}
