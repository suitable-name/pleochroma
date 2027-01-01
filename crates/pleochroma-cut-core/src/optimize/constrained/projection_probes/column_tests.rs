//! One finite-difference column: its sign and denominator at a bound, and when there is none.
use super::{FeasibleSpace, Probes, Seen, Watch};
use crate::{
    Design,
    optimize::{
        constrained::tests::{feasible, octahedron, space},
        space::SearchSpace,
        tests::fixtures::column_bits,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveControl};
use std::sync::atomic::{AtomicBool, Ordering};

/// The finite-difference steps of an angle and of a normalized depth.
const ANGLE_H: f64 = 2e-3;
const MAST_H: f64 = 2e-5;

/// The octahedron with its first crown facet turned to 45.2 degrees, the angle of that facet
/// and its pin as the variables, and the residuals there.
struct Iterate {
    feasible: FeasibleSpace,
    seed: Design,
    x: Vec<f64>,
    current: Vec<f64>,
}

impl Iterate {
    fn new(depth: Option<f64>) -> Self {
        let original = octahedron();
        let feasible = feasible(&original, vec![0], vec![0]);
        let mut seed = original;
        seed.tiers[0].angle_deg = 45.2;
        let scale = feasible.baseline.scale();
        if let Some(depth) = depth {
            seed.tiers[0].constraint = MeetConstraint::ScaleReference(depth * scale);
        }
        let x = feasible.parameters(&seed).expect("pinned");
        let current = feasible
            .baseline
            .residuals(&seed, &SolveControl::default())
            .expect("residuals");
        Self {
            feasible,
            seed,
            x,
            current,
        }
    }

    fn probes<'a>(&'a self, space: &'a SearchSpace) -> Probes<'a> {
        self.feasible
            .probes(&self.seed, &self.x, &self.current, space)
    }

    /// The difference quotient of a design built by hand, `step` away in `variable`.
    fn sample(&self, variable: usize, step: f64) -> Vec<f64> {
        let mut design = self.seed.clone();
        if variable == 0 {
            design.tiers[0].angle_deg = self.x[0] + step;
        } else {
            let mast = (self.x[1] + step) * self.feasible.baseline.scale();
            design.tiers[0].constraint = MeetConstraint::ScaleReference(mast);
        }
        self.feasible
            .baseline
            .residuals(&design, &SolveControl::default())
            .expect("residuals")
            .iter()
            .zip(&self.current)
            .map(|(a, b)| (a - b) / step)
            .collect()
    }
}

/// An angle at its lower bound is probed forward and at its upper bound backward, over
/// the signed step. Fails for a backward difference divided by `+h` (every sign flips).
#[test]
fn an_angle_at_either_bound_is_probed_inward_over_the_signed_step() {
    let at = Iterate::new(None);
    let angle = at.x[0];
    for (bounds, step) in [
        ((angle, angle + 1.0), ANGLE_H),
        ((angle - 1.0, angle), -ANGLE_H),
    ] {
        let bounded = space(&[(0, bounds)]);
        let columns = at
            .probes(&bounded)
            .columns(&SolveControl::default())
            .expect("columns");
        assert_eq!(columns.len(), 2);
        let expected = at.sample(0, step);
        assert!(expected.iter().any(|v| v.abs() > 1e-4), "premise: it moves");
        assert_eq!(
            column_bits(&columns[..1]),
            column_bits(&[expected]),
            "{step}"
        );
        assert_eq!(
            column_bits(&columns[1..]),
            column_bits(&[at.sample(1, MAST_H)]),
            "the pin is probed forward"
        );
    }
}

/// A depth nearer to its floor than one step is probed forward only. A depth has no
/// upper bound in the projection.
#[test]
fn a_depth_at_its_floor_is_probed_forward() {
    let at = Iterate::new(Some(MAST_H / 2.0));
    assert!(at.x[1] - MAST_H < 0.0, "premise: no room below");
    let columns = at
        .probes(&space(&[]))
        .columns(&SolveControl::default())
        .expect("columns");
    let expected = at.sample(1, MAST_H);
    assert!(expected.iter().any(|v| v.abs() > 1e-4), "premise: it moves");
    assert_eq!(column_bits(&columns[1..]), column_bits(&[expected]));
}

/// Only a variable blocked both ways has the zero column; no variables give no columns,
/// and a residual count that differs gives no Jacobian.
#[test]
fn blocked_empty_and_mismatched_columns() {
    let at = Iterate::new(None);
    let fixed = space(&[(0, (at.x[0], at.x[0]))]);
    let control = SolveControl::default();
    let columns = at.probes(&fixed).columns(&control).expect("columns");
    assert_eq!(column_bits(&columns[..1]), [vec![0; at.current.len()]]);
    assert!(columns[1].iter().any(|v| v.abs() > 1e-4));

    let open = space(&[]);
    let mut none = at.probes(&open);
    none.x = &[];
    assert_eq!(none.columns(&control), Some(Vec::new()));

    let short = &at.current[1..];
    let mut long = at.current.clone();
    long.push(0.0);
    for current in [short, &long[..]] {
        let mut probes = at.probes(&open);
        probes.current = current;
        assert_eq!(probes.columns(&control), None, "{}", current.len());
    }
}

/// A stop that arrives while a probe is solved gives no Jacobian, in the only column and
/// in the last one. Fails on the code that answered a stopped probe with the zero column.
#[test]
fn a_stop_inside_a_probe_is_not_a_blocked_direction() {
    let at = Iterate::new(None);
    let open = space(&[]);
    // The entry look passes; every later one, inside the first probe's solve, stops.
    let polls = std::cell::Cell::new(0_usize);
    let stop = || {
        polls.set(polls.get() + 1);
        polls.get() > 1
    };
    let mut only = at.probes(&open);
    only.x = &at.x[..1];
    assert_eq!(only.columns(&SolveControl::with_stop(&stop)), None);

    let cancel = AtomicBool::new(false);
    let see = |seen: Seen| {
        if seen == Seen::Starting(1) {
            cancel.store(true, Ordering::Relaxed);
        }
        true
    };
    let mut probes = at.probes(&open);
    probes.watch = Some(Watch {
        first_is_slow: Some(false),
        see: &see,
    });
    assert_eq!(probes.columns(&SolveControl::with_cancel(&cancel)), None);
    cancel.store(false, Ordering::Relaxed);
    assert!(at.probes(&open).columns(&SolveControl::default()).is_some());
}
