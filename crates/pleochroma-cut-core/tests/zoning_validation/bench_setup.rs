//! The setup the benchmark example builds: its settings are checked, and the truth's zones grow
//! with the stone.

use pleochroma::optics::zoning::ZoneShape;

use super::synth::{ColourCase, MAX_MESH_LEVELS, SetupSpec, Truth};

/// `--views 0` would divide by zero (NaN pixels per view), and a non-positive stone
/// size or a mesh past the limit in a panic deep in the tracer. The spec refuses each with a
/// reason, and the defaults stay valid.
#[test]
fn a_setup_with_no_views_or_an_out_of_range_setting_is_refused() {
    assert_eq!(SetupSpec::default().validate(), Ok(()));
    let refused = |spec: SetupSpec, word: &str| {
        let why = spec.validate().expect_err("the setting must be refused");
        assert!(why.contains(word), "the reason names the setting: {why}");
    };
    refused(
        SetupSpec {
            views: 0,
            ..SetupSpec::default()
        },
        "view",
    );
    refused(
        SetupSpec {
            scale: 0.0,
            ..SetupSpec::default()
        },
        "scale",
    );
    refused(
        SetupSpec {
            scale: f64::NAN,
            ..SetupSpec::default()
        },
        "scale",
    );
    refused(
        SetupSpec {
            px_per_mm: -1.0,
            ..SetupSpec::default()
        },
        "px/mm",
    );
    refused(
        SetupSpec {
            mesh_levels: MAX_MESH_LEVELS + 1,
            ..SetupSpec::default()
        },
        "mesh",
    );
    refused(
        SetupSpec {
            window: [10, 10, 10, 20],
            ..SetupSpec::default()
        },
        "window",
    );
}

/// `--stone-mm` scales the truth's zones with the rough, or a larger stone would have its
/// boundaries near the middle. The scaled truth multiplies every length of the geometry and keeps
/// the angles.
#[test]
fn the_zones_of_the_truth_grow_with_the_stone() {
    let truth = Truth::new(ColourCase::Banded, 0.3);
    let scaled = truth.scaled(2.5);
    let zones = |t: &Truth| {
        t.geometry
            .as_ref()
            .expect("a banded truth has zones")
            .zones
            .clone()
    };
    let (base, big) = (zones(&truth), zones(&scaled));
    assert_eq!(base.len(), 3);
    assert_eq!(big.len(), base.len());
    match (&base[0].shape, &big[0].shape) {
        (
            ZoneShape::HalfSpace {
                normal: n0,
                offset: o0,
            },
            ZoneShape::HalfSpace {
                normal: n1,
                offset: o1,
            },
        ) => {
            assert_eq!(n0, n1);
            assert!((o1 - 2.5 * o0).abs() < 1e-12, "{o0} -> {o1}");
        }
        other => panic!("the first zone is a half space: {other:?}"),
    }
    match (&base[1].shape, &big[1].shape) {
        (ZoneShape::CoaxialPrism { r_out: r0, .. }, ZoneShape::CoaxialPrism { r_out: r1, .. }) => {
            assert!((r1 - 2.5 * r0).abs() < 1e-12, "{r0} -> {r1}");
        }
        other => panic!("the second zone is a prism: {other:?}"),
    }
    match (&base[2].shape, &big[2].shape) {
        (
            ZoneShape::Sector {
                angle_from: a0,
                angle_to: b0,
                ..
            },
            ZoneShape::Sector {
                angle_from: a1,
                angle_to: b1,
                ..
            },
        ) => assert_eq!((a0, b0), (a1, b1)),
        other => panic!("the third zone is a sector: {other:?}"),
    }
}
