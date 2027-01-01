//! The skies and the head shadow, against angles and heights worked out by hand.

use super::*;
use crate::{
    color::metrics::{LeafKind, RigSky, STANDARD_HEAD_DEG},
    optics::raytracer::{DEFAULT_HEAD_SHADOW_COSINES, LightingPreset, environment::rig},
};

/// The unit direction `deg` degrees from `+y` toward `+x`.
fn at_angle(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// The unit direction with the height `c` over the girdle plane, toward `+x`.
fn at_height(c: f32) -> Vec3 {
    Vec3::new(((1.0 - c) * (1.0 + c)).sqrt(), c, 0.0)
}

/// Twenty directions over the whole sphere, from `y = 0.95` down to `y = -0.95`.
fn spread() -> [Vec3; 20] {
    std::array::from_fn(|k| {
        let k = k as f32;
        let y = k.mul_add(-0.1, 0.95);
        let radius = ((1.0 - y) * (1.0 + y)).sqrt();
        let (sin, cos) = (k * 2.4).sin_cos();
        Vec3::new(radius * cos, y, radius * sin)
    })
}

/// Twenty directions above the girdle plane and below the horizon of an eye 40 degrees from
/// `+y` toward `+x`.
///
/// With `b` from 8 to 32.7 degrees and `c` from -30 to 27 degrees the direction
/// `(-cos b cos c, sin b cos c, sin c)` has the height `sin b cos c >= 0.12` and, against that
/// eye, the cosine `sin(b - 40) cos c <= -0.11`. Both are outside the horizon blend of 0.05.
fn between_the_horizons() -> [Vec3; 20] {
    std::array::from_fn(|k| {
        let k = k as f32;
        let (height_sin, height_cos) = k.mul_add(1.3, 8.0).to_radians().sin_cos();
        let (aside, along) = k.mul_add(3.0, -30.0).to_radians().sin_cos();
        Vec3::new(-height_cos * along, height_sin * along, aside)
    })
}

fn five_domes() -> [Sky; 5] {
    [
        Sky::standard(),
        Sky::other_motion(),
        Sky::even_dome(),
        Sky::fading_dome(),
        Sky::mid_dome(),
    ]
}

/// The light of `dir` through an up-facing facet, with no head.
fn open(sky: &Sky, dir: Vec3, axis: Vec3) -> f32 {
    sky.light_toward(dir, false, axis, axis, Head::none()).open
}

fn near(value: f32, expected: f32, tolerance: f32) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{value} against {expected}"
    );
}

fn same(value: f32, expected: f32) {
    assert_eq!(
        value.to_bits(),
        expected.to_bits(),
        "{value} against {expected}"
    );
}

/// Fails when the two anchors differ with the eye over the table, or when the
/// standard and the second motion agree at a tilt.
///
/// Table-up both zeniths are `+y`. With the eye at 40 degrees the twenty directions are lit by
/// the dome of the stone and behind the horizon of the viewer.
#[test]
fn the_two_anchors_agree_table_up_and_differ_tilted() {
    let (standard, walk_around) = (Sky::standard(), Sky::other_motion());
    for dir in spread() {
        same(
            open(&standard, dir, Vec3::Y),
            open(&walk_around, dir, Vec3::Y),
        );
    }
    same(open(&standard, Vec3::Y, Vec3::Y), 1.0);
    same(open(&standard, -Vec3::Y, Vec3::Y), 0.0);

    let eye = at_angle(40.0);
    for dir in between_the_horizons() {
        same(open(&standard, dir, eye), 0.0);
        same(open(&walk_around, dir, eye), 1.0);
    }
}

/// Fails when `Sky::standard` is anchored to the stone at a pose tilted by 40 degrees.
#[test]
fn the_standard_stays_with_the_viewer() {
    let eye = at_angle(40.0);
    let viewer = Dome::closed(Law::Uniform, Anchor::Viewer);
    let stone = Dome::closed(Law::Uniform, Anchor::Stone);
    for dir in between_the_horizons() {
        let standard = open(&Sky::standard(), dir, eye);
        same(standard, viewer.radiance_toward(dir, false, eye));
        same(standard, 0.0);
        same(stone.radiance_toward(dir, false, eye), 1.0);
    }
}

/// Fails when the even dome of the comparison is not the dome of the standard, for
/// example when it is anchored to the stone.
#[test]
fn the_even_dome_is_the_standards_dome() {
    let (standard, even) = (Sky::standard(), Sky::even_dome());
    for eye in [Vec3::Y, at_angle(40.0), Vec3::new(0.0, 0.6, 0.8)] {
        for dir in spread() {
            same(open(&even, dir, eye), open(&standard, dir, eye));
        }
        same(open(&even, eye, eye), 1.0);
        same(open(&even, -eye, eye), 0.0);
    }
    for dir in between_the_horizons() {
        same(open(&even, dir, at_angle(40.0)), 0.0);
    }
}

/// Fails when a sky gives light to a down-facing exit, or takes it from an up-facing
/// one.
///
/// The direction is at 45 degrees from the zenith, where the three laws read 1,
/// `cos 45 = 0.707_106_77` and `2 cos 45 sin 45 = 1`. The test dome without the closed back
/// shows that the direction itself is lit.
#[test]
fn a_down_facing_exit_is_dark_in_every_sky() {
    let dir = at_angle(45.0);
    let eye = Vec3::Z;
    let expected = [1.0, 1.0, 1.0, std::f32::consts::FRAC_1_SQRT_2, 1.0];
    for (sky, expected) in five_domes().iter().zip(expected) {
        let back = sky.light_toward(dir, true, Vec3::Y, eye, Head::soft(16.0));
        same(back.open, 0.0);
        same(back.seen, 0.0);
        let front = sky.light_toward(dir, false, Vec3::Y, eye, Head::soft(16.0));
        near(front.open, expected, 1e-6);
        same(front.seen, front.open);
    }
    for law in [Law::Uniform, Law::Cosine, Law::MidHeight] {
        let open_back = Dome::open_back(law, Anchor::Viewer);
        let closed = Dome::closed(law, Anchor::Viewer);
        same(
            open_back.radiance_toward(dir, true, Vec3::Y),
            closed.radiance_toward(dir, false, Vec3::Y),
        );
        assert!(open_back.radiance_toward(dir, true, Vec3::Y) > 0.7);
    }
}

/// Fails when one of the three laws has another curve.
///
/// Uniform is `t^2 (3 - 2t)` with `t = (c + 0.05) / 0.1`: 0.5 at `c = 0`, and at `c = 0.025`
/// `t = 0.75` gives `0.5625 * 1.5 = 0.84375`. Cosine is `max(c, 0)`. `MidHeight` is
/// `2 c sqrt(1 - c^2)`: `2 * 0.6 * 0.8 = 0.96`, `2 * 0.5 * sqrt(0.75) = 0.866_025_4`.
#[test]
fn each_law_has_its_known_heights() {
    let cases: [(Law, &[(f32, f32)]); 3] = [
        (
            Law::Uniform,
            &[(0.0, 0.5), (0.025, 0.84375), (0.6, 1.0), (-0.6, 0.0)],
        ),
        (
            Law::Cosine,
            &[(0.25, 0.25), (0.6, 0.6), (1.0, 1.0), (-0.6, 0.0)],
        ),
        (
            Law::MidHeight,
            &[
                (0.5, 0.866_025_4),
                (0.6, 0.96),
                (std::f32::consts::FRAC_1_SQRT_2, 1.0),
                (1.0, 0.0),
                (-0.6, 0.0),
            ],
        ),
    ];
    for (law, heights) in cases {
        let dome = Dome::closed(law, Anchor::Stone);
        for &(c, expected) in heights {
            near(
                dome.radiance_toward(at_height(c), false, Vec3::X),
                expected,
                1e-6,
            );
        }
    }
}

/// Fails when the budget is offered under another law than the even one.
#[test]
fn only_the_uniform_law_has_a_budget() {
    let budgets: Vec<bool> = five_domes().iter().map(Sky::has_budget).collect();
    assert_eq!(budgets, [true, true, true, false, false]);
}

/// Fails when the soft head is not the picture's, for example a hard cone at 16
/// degrees.
///
/// The pair of 16 degrees is `cos 18` and `cos 14`. At 13.9 degrees from the eye the cosine is
/// above `cos 14` (visibility 0), at 18.1 below `cos 18` (visibility 1). Between them the
/// visibility is `1 - t^2 (3 - 2t)` with `t = (cos a - cos 18) / (cos 14 - cos 18)`: 0.1313 at
/// 15 degrees, 0.4544 at 16, 0.8174 at 17.
#[test]
fn the_head_edge_is_the_pictures() {
    let head = Head::soft(16.0);
    let eye = at_angle(40.0);
    let off_eye = |deg: f32| at_angle(40.0 + deg);
    same(head.visibility(off_eye(13.9), eye), 0.0);
    same(head.visibility(off_eye(18.1), eye), 1.0);
    for (deg, expected) in [(14.5, None), (15.0, Some(0.1313)), (17.5, None)]
        .into_iter()
        .chain([(16.0, Some(0.4544)), (17.0, Some(0.8174))])
    {
        let dir = off_eye(deg);
        same(
            head.visibility(dir, eye),
            rig::observer_visibility(dir, eye, DEFAULT_HEAD_SHADOW_COSINES),
        );
        if let Some(expected) = expected {
            near(head.visibility(dir, eye), expected, 1e-3);
        }
    }
}

/// Fails when a head that is off takes any light, even at the eye direction.
#[test]
fn no_head_is_exactly_one() {
    let eye = at_angle(40.0);
    let heads = [
        Head::none(),
        Head::soft(0.0),
        Head::soft(-5.0),
        Head::hard(0.0),
        Head::hard(-1.0),
    ];
    for head in heads {
        for dir in [eye, at_angle(40.5), -eye, Vec3::Y] {
            same(head.visibility(dir, eye), 1.0);
        }
    }
    // The control: a head that is on takes the light at the eye.
    same(Head::soft(16.0).visibility(eye, eye), 0.0);
    same(Head::hard(16.0).visibility(eye, eye), 0.0);
}

/// Fails when the even law of a dome on the stone is not the picture's horizon blend.
///
/// The twenty heights run from -0.095 to 0.095 in steps of 0.01; the ten from -0.045 to 0.045
/// lie inside the blend.
#[test]
fn the_horizon_is_the_pictures() {
    let sky = Sky::other_motion();
    let mut inside = 0;
    for k in 0..20_u8 {
        let dir = at_height(f32::from(k).mul_add(0.01, -0.095));
        let value = open(&sky, dir, at_angle(40.0));
        same(value, rig::horizon_blend(dir));
        inside += usize::from(value > 0.0 && value < 1.0);
    }
    assert_eq!(inside, 10);
}

/// Items B1 and B2: fails when the Grading tray or the Contrast view is read under another sky
/// or head than the standard with the scene's head angle, or when another lighting is measured
/// under it or gets a head of the figures'.
///
/// A head of 23 degrees is dark within 21 degrees of the eye and gone at 25.
#[test]
fn the_grading_tray_and_the_contrast_view_map_to_the_standard_with_the_scenes_head() {
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let scene = preset.studio(1.0, 0.85, 0.95);
        assert_eq!(
            metric_sky(&scene),
            Some((Sky::standard(), Head::soft(STANDARD_HEAD_DEG)))
        );

        let turned = scene.for_viewer(-at_angle(40.0)).with_head_shadow(23.0);
        let (sky, head) = metric_sky(&turned).expect("a viewer lighting");
        assert_eq!(sky, Sky::standard());
        same(head.visibility(at_angle(20.9), Vec3::Y), 0.0);
        same(head.visibility(at_angle(25.1), Vec3::Y), 1.0);
        let between = head.visibility(at_angle(22.0), Vec3::Y);
        assert!(between > 0.0 && between < 1.0, "{between}");

        let (_, off) = metric_sky(&scene.with_head_shadow(0.0)).expect("a viewer lighting");
        same(off.visibility(Vec3::Y, Vec3::Y), 1.0);
    }
    let others: Vec<LightingPreset> = LightingPreset::ALL
        .into_iter()
        .filter(|preset| !matches!(preset, LightingPreset::IsoHemisphere | LightingPreset::Aset))
        .collect();
    assert_eq!(others.len(), LightingPreset::ALL.len() - 2);
    let mut rigs = 0;
    for preset in others {
        let scene = preset.studio(1.0, 0.85, 0.95);
        let found = metric_sky(&scene);
        // The presets of one narrow spectral line light no white paper.
        if preset.uv_line().is_some() {
            assert_eq!(found, None, "{preset:?}");
            continue;
        }
        let (sky, head) = found.expect("a rig sky");
        assert_eq!(Some(sky), RigSky::new(&scene).map(Sky::Rig), "{preset:?}");
        assert_eq!(head, Head::none(), "{preset:?}");
        rigs += 1;
    }
    assert_eq!(rigs, 11);
}

/// Fails when the reported head is not the one the figures are scored with: the
/// scene's clamped angle where the figures have a head, else none.
#[test]
fn the_reported_head_is_the_one_the_figures_use() {
    let reported =
        |environment: EnvironmentSource<'_>| figure_head_deg(&environment).map(f32::to_bits);
    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::Aset,
        LightingPreset::LightTent,
        LightingPreset::DaylightDome,
        LightingPreset::DaylightSun,
    ] {
        let scene = preset.studio(1.0, 0.85, 0.95);
        assert_eq!(
            reported(scene.with_head_shadow(19.0)),
            Some(19.0_f32.to_bits()),
            "{preset:?}"
        );
        assert_eq!(
            reported(scene.with_head_shadow(120.0)),
            Some(88.0_f32.to_bits())
        );
        assert_eq!(reported(scene.with_head_shadow(0.0)), None, "{preset:?}");
    }
    for preset in [LightingPreset::RingLights, LightingPreset::DarkSpotlight] {
        let scene = preset.studio(1.0, 0.85, 0.95).with_head_shadow(19.0);
        assert_eq!(reported(scene), None, "{preset:?}");
    }
    let map = crate::renderer::env_map::EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    assert_eq!(reported(EnvironmentSource::hdr(&map)), None);
}

/// Fails when a sink would read a leaf other than by its direction and facet flag, or
/// when `seen` is not `open` times the head's visibility.
///
/// The leaves lie 0, 9, .. 171 degrees from the eye at changing azimuths; every fourth one
/// leaves through the back.
#[test]
fn the_light_of_a_leaf_is_that_of_its_direction() {
    let eye = at_angle(40.0);
    let (side, third) = (eye.cross(Vec3::Z).normalize(), Vec3::Z);
    let leaves: Vec<Leaf> = (0..20_u8)
        .map(|k| {
            let (sin, cos) = (f32::from(k) * 9.0).to_radians().sin_cos();
            let (turn_sin, turn_cos) = (f32::from(k) * 1.7).sin_cos();
            let across = side * turn_cos + third * turn_sin;
            Leaf {
                dir: eye * cos + across * sin,
                weight: 0.5,
                exit_cos: 1.0,
                len: 1.0,
                exit_facet: 0,
                reflections: 0,
                kind: LeafKind::Refracted,
                down_facing: k % 4 == 3,
                ray: 0,
                guest: false,
                unsplit: false,
                path_start: 0,
                path_len: 0,
            }
        })
        .collect();

    let head = Head::soft(16.0);
    let mut shaded = 0;
    for sky in five_domes() {
        let Sky::Dome(dome) = sky else {
            panic!("a dome");
        };
        for leaf in &leaves {
            let light = sky.light(leaf, eye, eye, head);
            let toward = sky.light_toward(leaf.dir, leaf.down_facing, eye, eye, head);
            same(light.open, toward.open);
            same(light.seen, toward.seen);
            same(
                light.open,
                dome.radiance_toward(leaf.dir, leaf.down_facing, eye),
            );
            same(light.seen, light.open * head.visibility(leaf.dir, eye));
            shaded += usize::from(light.seen < light.open);

            let bare = sky.light(leaf, eye, eye, Head::none());
            same(bare.seen, bare.open);
            same(bare.open, light.open);
        }
    }
    // The leaf along the eye is inside the head under every dome that lights it.
    assert!(shaded >= 3, "{shaded}");
}

/// Item B1, `anchor_and_edge_controls`: fails when an edge of the hard or the soft head moves by
/// one `f32`, when the sky axis and the eye are exchanged, when a height is read against world
/// `+y`, or when dark ground and the closed back are one rule.
///
/// With the eye at `+y` the cosine of a direction to the eye is its `y`, so the probes meet the
/// edge cosines bit for bit.
#[test]
fn anchor_and_edge_controls() {
    let eye = Vec3::Y;
    let probe = |cos: f32| Vec3::new(((1.0 - cos) * (1.0 + cos)).sqrt(), cos, 0.0);

    // The hard edge: 0 only strictly inside the cone.
    for deg in [10.0_f32, 16.0] {
        let edge = deg.to_radians().cos();
        let hard = Head::hard(deg);
        same(hard.visibility(probe(edge), eye), 1.0);
        same(hard.visibility(probe(edge.next_up()), eye), 0.0);
        same(hard.visibility(probe(edge.next_down()), eye), 1.0);
        same(Head::none().visibility(probe(edge.next_up()), eye), 1.0);
    }

    // The soft edge of 16 degrees runs from 1 at the outer cosine to 0 at the inner one.
    let [outer, inner] = DEFAULT_HEAD_SHADOW_COSINES;
    let soft = Head::soft(16.0);
    same(soft.visibility(probe(outer.next_down()), eye), 1.0);
    same(soft.visibility(probe(outer), eye), 1.0);
    near(
        soft.visibility(probe(f32::midpoint(outer, inner)), eye),
        0.5,
        1e-4,
    );
    same(soft.visibility(probe(inner), eye), 0.0);
    same(soft.visibility(probe(inner.next_up()), eye), 0.0);

    // The head is at the eye and the zenith is the axis: `cos 40 = 0.766_044_4`.
    let fading = Sky::fading_dome();
    let tilted = at_angle(40.0);
    let at_eye = fading.light_toward(tilted, false, Vec3::Y, tilted, soft);
    near(at_eye.open, 0.766_044_4, 1e-6);
    same(at_eye.seen, 0.0);
    let at_zenith = fading.light_toward(Vec3::Y, false, Vec3::Y, tilted, soft);
    near(at_zenith.open, 1.0, 1e-6);
    same(at_zenith.seen, at_zenith.open);
    // The zenith of a tilted viewer: world `+y` would read `cos 40` here.
    near(open(&fading, tilted, tilted), 1.0, 1e-6);

    // Dark ground is the law's: an up-facing exit whose direction points down. The closed back
    // is the facet's: a direction at the zenith through a down-facing one.
    for law in [Law::Uniform, Law::Cosine] {
        let closed = Dome::closed(law, Anchor::Viewer);
        let open_back = Dome::open_back(law, Anchor::Viewer);
        same(closed.radiance_toward(at_height(-0.6), false, Vec3::Y), 0.0);
        same(
            open_back.radiance_toward(at_height(-0.6), true, Vec3::Y),
            0.0,
        );
        same(closed.radiance_toward(Vec3::Y, true, Vec3::Y), 0.0);
        same(open_back.radiance_toward(Vec3::Y, true, Vec3::Y), 1.0);
    }
}
