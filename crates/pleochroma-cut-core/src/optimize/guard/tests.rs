//! The guard at its acceptance edges: each floor at and just past its value, one baseline
//! figure at a time, through the guard and through the candidate gate.

use super::{ShapeGuard, band_admits, girdle_admits, ring_present, table_tiers};
use crate::{
    design::{AlignedMasts, Design, GirdleBand, KNIFE_EDGE_GAP, girdle_band_in, tier_plane_ranges},
    optimize::{
        CANONICAL_LIGHTING_PRESET, ObjectiveWeights,
        candidate::{self, BaselineWarningCounts, CandidateOutcome},
        tests::fixtures::brilliant,
    },
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::{MeetConstraint, SolvedTier},
        stone_metrics::{SolidMesh, SolidMetrics, SolidStatus, build_solid_mesh_and_measure},
    },
    optics::materials::GemMaterial,
};

struct Stone {
    design: Design,
    solved: Vec<SolvedTier>,
    planes: Vec<(DVec3, f64)>,
    mesh: SolidMesh,
    metrics: SolidMetrics,
}

fn stone(design: Design) -> Stone {
    let solved = design.solve().expect("the design solves");
    let planes = design.planes_from_solved(&solved);
    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&planes) else {
        panic!("the design closes and measures");
    };
    Stone {
        design,
        solved,
        planes,
        mesh,
        metrics,
    }
}

impl Stone {
    fn thickness(&self) -> f64 {
        self.metrics.girdle_thickness.expect("a girdle")
    }

    fn band(&self) -> GirdleBand {
        let ranges = tier_plane_ranges(&self.design, &self.solved);
        girdle_band_in(&self.design, &ranges, &self.planes, &self.mesh).expect("a girdle band")
    }

    fn measured(&self, mesh: &SolidMesh, metrics: Option<&SolidMetrics>) -> ShapeGuard {
        ShapeGuard::measure(&self.design, &self.solved, &self.planes, mesh, metrics, 0.5)
    }

    fn admitted(&self, guard: &ShapeGuard, mesh: &SolidMesh) -> bool {
        guard.admits(
            &self.design,
            &self.solved,
            &self.planes,
            mesh,
            Some(&self.metrics),
        )
    }

    /// Whether the candidate gate accepts this stone under `guard`, its own warnings being
    /// the baseline, so nothing but the guard can reject it.
    fn passes_the_gate(&self, guard: &ShapeGuard) -> bool {
        let material = GemMaterial::diamond();
        let weights = ObjectiveWeights::default();
        let baseline = BaselineWarningCounts::count(&crate::check_manufacturability(
            &self.design,
            &self.solved,
            crate::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
        let scoring = candidate::Scoring::for_test(
            &material,
            &weights,
            &baseline,
            CANONICAL_LIGHTING_PRESET,
            Some(guard),
            None,
            candidate::preform_volume(&self.design),
        );
        matches!(
            candidate::evaluate_candidate(&self.design, &scoring),
            CandidateOutcome::Accepted { .. }
        )
    }
}

/// A guard holding exactly these starting figures, both floors at one half.
const fn holding(
    baseline_girdle: Option<f64>,
    baseline_band: Option<GirdleBand>,
    table_tiers: Vec<usize>,
) -> ShapeGuard {
    ShapeGuard {
        min_girdle_fraction: 0.5,
        min_thinnest_fraction: 0.5,
        baseline_girdle,
        baseline_band,
        table_tiers,
    }
}

const fn walls(min_thickness: f64, live_walls: usize) -> GirdleBand {
    GirdleBand {
        min_thickness,
        live_walls,
    }
}

/// A thickness at the floor passes and the next figure below it does not, and nothing is
/// not a band; fails when `>=` becomes `>` or a zero thickness counts.
#[test]
fn the_girdle_floor_is_inclusive() {
    assert!(girdle_admits(Some(0.5), 0.5, Some(0.25)));
    assert!(!girdle_admits(Some(0.5), 0.5, Some(0.25_f64.next_down())));
    assert!(girdle_admits(Some(0.5), 0.0, Some(f64::MIN_POSITIVE)));
    assert!(!girdle_admits(Some(0.5), 0.0, Some(0.0)));
    assert!(girdle_admits(None, 0.5, None));
}

/// The thinnest-point floor is inclusive, the knife-edge floor exclusive and a lost wall
/// rejects; fails when either comparison moves or a knife-edge start stops asking for walls.
#[test]
fn the_band_floors_and_walls_at_their_edges() {
    let admits = |start, floor, band| band_admits(Some(start), floor, Some(band));
    assert!(admits(walls(0.5, 4), 0.5, walls(0.25, 4)));
    assert!(!admits(walls(0.5, 4), 0.5, walls(0.25_f64.next_down(), 4)));
    assert!(!admits(walls(0.5, 4), 0.5, walls(0.25, 3)));
    assert!(admits(walls(0.5, 4), 0.5, walls(0.25, 5)));
    let above = KNIFE_EDGE_GAP.next_up();
    assert!(!admits(walls(0.5, 4), 0.0, walls(KNIFE_EDGE_GAP, 4)));
    assert!(admits(walls(0.5, 4), 0.0, walls(above, 4)));
    assert!(admits(walls(KNIFE_EDGE_GAP, 4), 0.5, walls(0.0, 4)));
    assert!(!admits(walls(KNIFE_EDGE_GAP, 4), 0.5, walls(0.0, 3)));
    assert!(!admits(walls(above, 4), 0.5, walls(0.0, 4)));
    assert!(band_admits(None, 0.5, None));
}

/// A ring needs three points and only the asked range counts; fails when two points are a
/// ring or a neighboring plane's ring is taken.
#[test]
fn a_ring_needs_three_points_inside_the_range() {
    let ring = |plane: usize, points: usize| (plane, vec![DVec3::ZERO; points]);
    let mesh = SolidMesh {
        rings: vec![ring(4, 4), ring(5, 2), ring(6, 3)],
        ..SolidMesh::default()
    };
    assert!(!ring_present(&mesh, &(5..6)));
    assert!(ring_present(&mesh, &(6..7)));
    assert!(ring_present(&mesh, &(5..7)));
    assert!(!ring_present(&mesh, &(7..9)));
}

/// Only a `+0.0` tier is a table; fails when the culet's `-0.0` counts.
#[test]
fn the_culet_is_not_a_table() {
    let design = brilliant();
    assert_eq!(design.tiers[7].angle_deg.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(table_tiers(&design).collect::<Vec<_>>(), [0]);
}

/// The table is looked up on its own plane: two points there are no facet though every
/// neighbor has its ring, three are. Both at measuring and at admitting.
#[test]
fn the_table_ring_is_read_on_the_table_tiers_own_plane() {
    let start = stone(brilliant());
    let plane = tier_plane_ranges(&start.design, &start.solved)[0].start;
    let with_points = |points: usize| {
        let mut mesh = start.mesh.clone();
        let (_, ring) = mesh
            .rings
            .iter_mut()
            .find(|(index, _)| *index == plane)
            .expect("the table has a ring");
        assert!(ring.len() >= 3);
        ring.truncate(points);
        mesh
    };
    let guard = start.measured(&start.mesh, Some(&start.metrics));
    assert_eq!(guard.table_tiers, [0]);
    for (points, present) in [(2, false), (3, true)] {
        let mesh = with_points(points);
        assert_eq!(start.admitted(&guard, &mesh), present, "{points} points");
        let tables = start.measured(&mesh, Some(&start.metrics)).table_tiers;
        assert_eq!(tables == [0], present, "{points} points");
    }
}

/// `measure` keeps a positive thickness only and never a negative floor; fails when a
/// zero thickness becomes a baseline or a floor goes below zero.
#[test]
fn missing_figures_are_no_baseline() {
    let start = stone(brilliant());
    let measured = start.measured(&start.mesh, Some(&start.metrics));
    assert_eq!(measured.baseline_girdle, Some(start.thickness()));
    assert_eq!(measured.baseline_band, Some(start.band()));
    let flat = SolidMetrics {
        girdle_thickness: Some(0.0),
        ..start.metrics
    };
    for metrics in [None, Some(&flat)] {
        assert_eq!(start.measured(&start.mesh, metrics).baseline_girdle, None);
    }
    let floors = ShapeGuard::measure(
        &start.design,
        &start.solved,
        &start.planes,
        &start.mesh,
        None,
        -1.0,
    );
    assert_eq!(floors.min_girdle_fraction.to_bits(), 0.0_f64.to_bits());
    let floors = measured.with_thinnest_fraction(Some(-1.0));
    assert_eq!(floors.min_thinnest_fraction.to_bits(), 0.0_f64.to_bits());
    let kept = floors.with_thinnest_fraction(None);
    assert_eq!(kept.min_thinnest_fraction.to_bits(), 0.0_f64.to_bits());
}

/// A candidate without metrics fails a girdle baseline and passes with none; a short mast
/// list fails even a guard that holds nothing, and measures no band or table.
#[test]
fn missing_metrics_and_misaligned_masts_are_judged_alone() {
    let start = stone(brilliant());
    let without_metrics = |guard: &ShapeGuard| {
        guard.admits(
            &start.design,
            &start.solved,
            &start.planes,
            &start.mesh,
            None,
        )
    };
    let girdle_only = holding(Some(start.thickness()), None, Vec::new());
    assert!(start.admitted(&girdle_only, &start.mesh));
    assert!(!without_metrics(&girdle_only));
    let nothing = holding(None, None, Vec::new());
    assert!(without_metrics(&nothing));

    let short = &start.solved[..start.solved.len() - 1];
    assert!(AlignedMasts::new(&start.design, short).is_none());
    assert!(!nothing.admits(
        &start.design,
        short,
        &start.planes,
        &start.mesh,
        Some(&start.metrics),
    ));
    let measured = ShapeGuard::measure(
        &start.design,
        short,
        &start.planes,
        &start.mesh,
        Some(&start.metrics),
        0.5,
    );
    assert_eq!(measured.baseline_girdle, Some(start.thickness()));
    assert_eq!(measured.baseline_band, None);
    assert_eq!(measured.table_tiers.len(), 0);
}

/// Checks `guard` on `candidate` both directly and through the candidate gate.
fn judged(candidate: &Stone, guard: &ShapeGuard, accepted: bool, case: &str) {
    assert_eq!(
        candidate.admitted(guard, &candidate.mesh),
        accepted,
        "{case}"
    );
    assert_eq!(candidate.passes_the_gate(guard), accepted, "{case}: gate");
}

/// With no baseline, and with a girdle baseline exactly twice the candidate's thickness
/// or one step more, the gate answers as the floor says; fails when the gate skips the guard or
/// the floor is exclusive.
#[test]
fn the_gate_applies_the_girdle_floor_at_its_edge() {
    let start = stone(brilliant());
    let twice = 2.0 * start.thickness();
    judged(
        &start,
        &holding(None, None, Vec::new()),
        true,
        "no baseline",
    );
    judged(
        &start,
        &holding(Some(twice), None, Vec::new()),
        true,
        "at the floor",
    );
    judged(
        &start,
        &holding(Some(twice.next_up()), None, Vec::new()),
        false,
        "below the floor",
    );
}

/// The thinnest point and the wall count at their edges through the gate, knife-edge
/// start included; fails when a newly lost wall is accepted.
#[test]
fn the_gate_applies_the_band_floor_and_the_wall_count() {
    let start = stone(brilliant());
    let GirdleBand {
        min_thickness,
        live_walls,
    } = start.band();
    assert!(min_thickness > KNIFE_EDGE_GAP);
    let twice = 2.0 * min_thickness;
    let cases = [
        (walls(twice, live_walls), true, "at the floor"),
        (walls(twice.next_up(), live_walls), false, "below the floor"),
        (walls(twice, live_walls + 1), false, "one wall lost"),
        (walls(twice, live_walls - 1), true, "one wall more"),
        (walls(0.0, live_walls), true, "knife-edge start"),
        (
            walls(0.0, live_walls + 1),
            false,
            "knife-edge start, a wall lost",
        ),
    ];
    for (band, accepted, case) in cases {
        judged(
            &start,
            &holding(None, Some(band), Vec::new()),
            accepted,
            case,
        );
    }
}

/// A candidate whose band has run out at its corners is rejected against a live start and
/// accepted against a start that was a knife edge already; fails when a knife edge passes a
/// floor or a knife-edge start still asks for thickness. Both break tiers stand 0.005 deeper,
/// which moves each girdle edge by about 0.0067, together more than the 0.005 the corners have.
#[test]
fn the_gate_judges_a_knife_edge_candidate_by_the_start_it_had() {
    let live = stone(brilliant()).band();
    assert!(!live.is_knife_edge());
    let mut design = brilliant();
    design.tiers[3].constraint = MeetConstraint::ScaleReference(0.665);
    design.tiers[6].constraint = MeetConstraint::ScaleReference(0.675);
    let pinched = stone(design);
    let band = pinched.band();
    assert!(band.is_knife_edge(), "{band:?}");
    assert_eq!(band.live_walls, live.live_walls);
    judged(
        &pinched,
        &holding(None, Some(live), Vec::new()),
        false,
        "a live start",
    );
    judged(
        &pinched,
        &holding(None, Some(walls(0.0, live.live_walls)), Vec::new()),
        true,
        "a knife-edge start",
    );
}

/// A table with no facet at the start is not asked for, and a held table that is gone
/// rejects; fails when every table tier is recorded or a lost one is accepted.
#[test]
fn the_gate_asks_for_the_tables_the_start_had() {
    let mut design = brilliant();
    let mut high = design.tiers[0].clone();
    high.name = "High Table".to_string();
    high.constraint = MeetConstraint::ScaleReference(9.0);
    design.tiers.push(high);
    let above = design.tiers.len() - 1;
    let start = stone(design);
    assert_eq!(table_tiers(&start.design).collect::<Vec<_>>(), [0, above]);
    let measured = start.measured(&start.mesh, Some(&start.metrics));
    assert_eq!(measured.table_tiers, [0]);
    judged(
        &start,
        &holding(None, None, vec![0]),
        true,
        "the real table",
    );
    judged(
        &start,
        &holding(None, None, vec![0, above]),
        false,
        "a table that is gone",
    );
}
