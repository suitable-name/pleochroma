//! The rig sky against the renderer's own lookup and meter, and against hand-worked values.

use std::f64::consts::PI;

use super::{
    super::{
        Head, Leaf, LeafKind, Ledger, LedgerSink, Sky,
        budget::{BudgetSink, EnergyRecord, HeadLadder, ladder_pairs},
        metric_sky,
        pose::trace_pose_ledger,
        test_stones::{AnalyticStone, plate, roof},
    },
    *,
};
use crate::{
    optics::raytracer::{
        camera::FACE_UP_PITCH,
        environment::{TRAY_ALBEDO_BLACK, TRAY_ALBEDO_WHITE, tray_radiance},
    },
    renderer::env_map::EnvironmentMap,
};

/// The default light pose of the program, radians.
const YAW: f32 = 48.0 * (std::f32::consts::PI / 180.0);
const PITCH: f32 = 72.0 * (std::f32::consts::PI / 180.0);

/// The presets whose spectrum is not one narrow line.
fn lit_presets() -> Vec<LightingPreset> {
    let lit: Vec<LightingPreset> = LightingPreset::ALL
        .into_iter()
        .filter(|preset| preset.uv_line().is_none())
        .collect();
    assert_eq!(lit.len(), 13);
    lit
}

fn scene(preset: LightingPreset) -> EnvironmentSource<'static> {
    preset.studio(1.0, YAW, PITCH)
}

fn sky_of(environment: &EnvironmentSource<'_>) -> RigSky {
    RigSky::new(environment).expect("a sky")
}

/// The unit direction `deg` degrees from `+y` toward `+x`.
fn at_angle(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// `count` directions spread over the upper half of the sphere.
fn upper(count: u16) -> impl Iterator<Item = Vec3> {
    (0..count).map(move |k| {
        let y = (f32::from(k) + 0.5) / f32::from(count);
        let radius = ((1.0 - y) * (1.0 + y)).sqrt();
        let (sin, cos) = (f32::from(k) * 2.4).sin_cos();
        Vec3::new(radius * cos, y, radius * sin)
    })
}

/// The direction of the key light of the pose `(yaw, pitch)`, from the pose's own definition.
fn key(yaw: f32, pitch: f32) -> Vec3 {
    let (sin_p, cos_p) = pitch.sin_cos();
    let (sin_y, cos_y) = yaw.sin_cos();
    Vec3::new(cos_p * sin_y, sin_p, cos_p * cos_y)
}

fn same(value: f32, expected: f32, what: &str) {
    assert_eq!(
        value.to_bits(),
        expected.to_bits(),
        "{what}: {value} against {expected}"
    );
}

fn close(value: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{what}: {value} against {expected}"
    );
}

fn view(stone: &AnalyticStone, yaw: f32, pitch: f32, grid: u16) -> Ledger {
    trace_pose_ledger(&stone.prepare(), yaw, pitch, grid, None, false).expect("a solid")
}

fn read(ledger: &Ledger, pairs: impl IntoIterator<Item = (Sky, Head)>) -> Vec<EnergyRecord> {
    let mut sink = BudgetSink::new(ledger.eye, pairs);
    ledger.replay(&mut sink);
    sink.finish().records.expect("cells on the stone")
}

/// A leaf through an up-facing facet.
fn leaf(kind: LeafKind, dir: Vec3, weight: f32) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 0.0,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// Fails when the white paper of a studio preset is not the renderer's metering value
/// times the spectral power at 550 nm, the exposure changes a ratio, or a pose that gives no
/// finite value still gives a sky.
#[test]
fn the_paper_reference_is_the_renderers_metering_value() {
    for preset in lit_presets() {
        let sky = sky_of(&scene(preset));
        let expected =
            studio_spec_power(preset, 550.0) * rig_irradiance_over_pi(preset, YAW, PITCH);
        same(sky.paper, expected, preset.label());

        let brighter = sky_of(&preset.studio(4.0, YAW, PITCH));
        same(brighter.paper, sky.paper, preset.label());
        for dir in upper(8) {
            same(
                brighter.factor(dir, Vec3::Y),
                sky.factor(dir, Vec3::Y),
                preset.label(),
            );
        }
    }
    let broken = LightingPreset::LightTent.studio(1.0, f32::NAN, PITCH);
    assert!(RigSky::new(&broken).is_none());
}

/// Fails when the sun is missing from the white paper, or enters without the spectral
/// factor.
///
/// The disc adds `radiance * solid angle * key.y / pi` in the rig's units, times the spectral
/// power of D65 at 550 nm, which is 1.040: `40000 * 6.965831e-5 * sin 72 / pi = 0.8435`.
#[test]
fn the_sun_is_in_the_paper_reference() {
    let preset = LightingPreset::DaylightSun;
    let spec = f64::from(studio_spec_power(preset, 550.0));
    close(spec, 1.0405, 1.0e-3, "D65 at 550 nm");
    let with_sun = f64::from(sky_of(&scene(preset)).paper);
    let dome = f64::from(sky_of(&scene(LightingPreset::DaylightDome)).paper);
    let part = spec * 40_000.0 * 6.965_831e-5 * 72.0_f64.to_radians().sin() / PI;
    close(with_sun - dome, part, 1.0e-5 * part, "the sun's part");
    close(part / with_sun, 0.82, 0.01, "the sun's share");
}

/// Fails when a uniform map is not as bright as the paper under it, or its exposure
/// counts.
#[test]
fn a_uniform_map_has_radiance_one_everywhere() {
    let map = EnvironmentMap::uniform(64, 32, [0.5; 3]);
    let sky = sky_of(&EnvironmentSource::hdr_at(&map, 3.0));
    let mut read = 0;
    for dir in upper(20) {
        close(f64::from(sky.factor(dir, Vec3::Y)), 1.0, 1.0e-3, "factor");
        read += 1;
    }
    assert_eq!(read, 20);
    // The copy holds the map's own luminance, 0.5, whatever the exposure.
    close(
        f64::from(sky.luminance(Vec3::Y, Vec3::Y)),
        0.5,
        1.0e-3,
        "luminance",
    );
}

/// Fails when a black map, or a map that is lit only below the horizon, gets a sky.
#[test]
fn a_dark_environment_gives_no_sky() {
    let black = EnvironmentMap::uniform(16, 8, [0.0; 3]);
    let below: Vec<[f32; 3]> = (0..16 * 8)
        .map(|k| [if k < 16 * 4 { 0.0 } else { 1.0 }; 3])
        .collect();
    let below = EnvironmentMap::from_rgb(16, 8, below).expect("a full buffer");
    for map in [&black, &below] {
        let environment = EnvironmentSource::hdr(map);
        assert!(RigSky::new(&environment).is_none());
        assert!(metric_sky(&environment).is_none());
    }
    let control = EnvironmentMap::uniform(16, 8, [1.0; 3]);
    assert!(metric_sky(&EnvironmentSource::hdr(&control)).is_some());
}

/// Fails when one of the two presets of one narrow spectral line gets a sky, or
/// another preset gets none.
#[test]
fn a_line_lamp_has_no_white_paper() {
    let mut without = 0;
    for preset in LightingPreset::ALL {
        let found = RigSky::new(&scene(preset)).is_some();
        assert_eq!(found, preset.uv_line().is_none(), "{}", preset.index());
        without += usize::from(!found);
    }
    assert_eq!(without, 2);
}

/// Fails when a head angle is read with the lights of another one (a debug build
/// asserts), lights are built per lookup, or the paper follows the head.
///
/// 17 degrees from the eye the head of 16 degrees lets 0.8174 pass, and the head of 30 degrees,
/// dark within 28, nothing. Above the horizon the tent has no other term that the head does not
/// scale.
#[test]
fn each_head_angle_has_its_own_lights() {
    let before = StudioLights::builds();
    let sky = sky_of(&scene(LightingPreset::LightTent));
    assert_eq!(StudioLights::builds() - before, 2, "the scene's and 0");
    let rungs = [0.0, 16.0, 30.0].map(|deg| sky.with_head(deg));
    assert_eq!(StudioLights::builds() - before, 5, "one per angle");

    let dir = at_angle(17.0);
    let [off, standard, wide] = rungs.each_ref().map(|rung| rung.factor(dir, Vec3::Y));
    assert!(off > standard && standard > wide, "{off} {standard} {wide}");
    close(
        f64::from(standard / off),
        0.8174,
        1.0e-3,
        "visibility at 17 degrees",
    );
    same(wide, 0.0, "inside the head of 30 degrees");
    for rung in &rungs {
        same(rung.paper, sky.paper, "paper");
    }
    assert_eq!(StudioLights::builds() - before, 5, "none per lookup");
}

/// Fails when the tray enters the light or the closed back goes.
///
/// Table-up the Plate under a window reflects only toward the eye, which is inside the head,
/// and lets the rest out of its back. Below the horizon the tent shows its own ground of
/// radiance 0.02, whatever the tray.
#[test]
fn a_window_does_not_count_the_backdrop_as_brilliance() {
    let preset = LightingPreset::LightTent;
    let ledger = view(&plate(1.54), 0.0, FACE_UP_PITCH, 48);
    let ground = 0.02 / f64::from(rig_irradiance_over_pi(preset, YAW, PITCH));
    let trays = [TRAY_ALBEDO_WHITE, TRAY_ALBEDO_BLACK].map(|albedo| {
        let environment = scene(preset).with_backdrop(tray_radiance(albedo, preset, YAW, PITCH));
        let below = sky_of(&environment).factor(Vec3::new(0.6, -0.8, 0.0), Vec3::Y);
        close(
            f64::from(below),
            ground,
            1.0e-6 * ground,
            "the rig's own ground",
        );
        let pair = metric_sky(&environment).expect("a sky");
        let off = metric_sky(&environment.with_head_shadow(0.0)).expect("a sky");
        let records = read(&ledger, [pair, off]);
        [records[0].brilliance_pct, records[1].brilliance_pct]
    });
    let [[white, white_off], [black, black_off]] = trays;
    same(white, black, "tray");
    same(white_off, black_off, "tray without the head");
    assert!(white < 10.0, "{white}");
    assert!(white_off > 0.0, "{white_off}");

    let open = sky_of(&scene(preset)).with_head(0.0).open_back();
    let lit = read(&ledger, [(Sky::Rig(open), Head::none())]).remove(0);
    assert!(
        lit.brilliance_pct > white_off + 0.5,
        "{}",
        lit.brilliance_pct
    );
}

/// The cells of the rows `rows` handed on to `inner`, the others not at all.
struct Rows<'a> {
    inner: &'a mut BudgetSink,
    rows: std::ops::RangeInclusive<u16>,
}

impl LedgerSink for Rows<'_> {
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[super::super::LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        if self.rows.contains(&j) {
            self.inner.cell(i, j, leaves, paths, facets, unresolved);
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

/// Fails when the sun is read without the acceptance cone, so that Brilliance jumps as
/// a pose turns through it.
///
/// The Roof turns every ray about its ridge, along z, back with the z component reversed. With
/// the key at yaw 90 degrees and elevation `p` and the eye at yaw 90 and elevation `p + d`
/// nothing has a z component, and the light returns along the elevation `p + d`: `|d|` from the
/// sun. The rows 8 to 13 of 24 meet the table within 0.6 of the ridge, where every ray meets
/// both slopes. The cone is linear in `|d|` and 3 degrees wide, so half a degree changes the
/// sun's part by a sixth, and a tenth of that step by a sixtieth.
///
/// How much light returns depends on the pose too: what the table reflects on its way out goes
/// round once more, and near the ridge that second round meets one slope or both. Brilliance is
/// therefore read per light that leaves toward the eye.
#[test]
fn the_sun_does_not_make_brilliance_jump() {
    let yaw = std::f32::consts::FRAC_PI_2;
    let environment = LightingPreset::DaylightSun
        .studio(1.0, yaw, PITCH)
        .with_head_shadow(0.0);
    let sky = Sky::Rig(sky_of(&environment));
    let stone = roof(2.42);
    let eval = stone.prepare();
    let brilliance = |offset_deg: f32| {
        let pitch = PITCH + offset_deg.to_radians();
        let ledger = trace_pose_ledger(&eval, yaw, pitch, 24, None, false).expect("a solid");
        let mut sink = BudgetSink::new(ledger.eye, [(sky.clone(), Head::none())]);
        ledger.replay(&mut Rows {
            inner: &mut sink,
            rows: 8..=13,
        });
        let reading = sink.finish();
        assert_eq!(reading.samples, 6 * 24);
        let returned: f32 = ledger.cells[8 * 24..14 * 24]
            .iter()
            .flat_map(|cell| ledger.leaves_of(cell))
            .filter(|leaf| leaf.kind == LeafKind::Refracted)
            .filter(|leaf| separation_deg(leaf.dir, ledger.eye) < 0.01)
            .map(|leaf| leaf.weight)
            .sum();
        assert!(returned > 0.6 * 144.0, "{returned}");
        reading.records.expect("cells")[0].brilliance_pct * 144.0 / returned
    };
    let largest_step = |values: &[f32]| {
        values
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max)
    };

    let coarse: Vec<f32> = (0..20_u8)
        .map(|k| brilliance((f32::from(k) - 10.0) * 0.5))
        .collect();
    let fine: Vec<f32> = (0..200_u8)
        .map(|k| brilliance((f32::from(k) - 100.0) * 0.05))
        .collect();
    let peak = coarse.iter().copied().fold(0.0_f32, f32::max);
    assert!(peak > 200.0, "the sun is met: {peak}");
    assert!(coarse[0] < peak / 4.0, "and left: {}", coarse[0]);
    let step = largest_step(&coarse);
    assert!(step < 1.002 * peak / 6.0, "{step} against a peak of {peak}");
    let ratio = step / largest_step(&fine);
    assert!(ratio > 5.0 && ratio < 20.0, "{ratio}");
}

/// Fails when the acceptance weight does not integrate to 1 on the sphere, or the
/// blurred copy of a bright texel does not keep its total.
///
/// The texel is row 7, column 3 of 32 x 16: `2 pi / 32 * (cos(7 pi / 16) - cos(8 pi / 16))`
/// steradians of radiance 1000.
#[test]
fn the_acceptance_weight_keeps_the_energy() {
    close(integral(acceptance_weight), 1.0, 1.0e-4, "the weight");

    let pixels = (0..32 * 16)
        .map(|k| [if k == 7 * 32 + 3 { 1000.0 } else { 0.0 }; 3])
        .collect();
    let map = EnvironmentMap::from_rgb(32, 16, pixels).expect("a full buffer");
    let expected = 1000.0 * 2.0 * PI / 32.0 * (7.0 * PI / 16.0).cos();
    let found: f64 = map
        .acceptance_luminance()
        .texels()
        .as_chunks::<360>()
        .0
        .iter()
        .enumerate()
        .map(|(y, row)| {
            let edge = |k: usize| (PI * k as f64 / 180.0).cos();
            let solid = 2.0 * PI / 360.0 * (edge(y) - edge(y + 1));
            row.iter().map(|&texel| f64::from(texel)).sum::<f64>() * solid
        })
        .sum();
    close(found, expected, 0.005 * expected, "total");
}

/// The integral over the sphere of `weight(theta)` out to 4 degrees, by the midpoint rule.
fn integral(weight: impl Fn(f64) -> f64) -> f64 {
    let step = 4.0_f64.to_radians() / 40_000.0;
    (0..40_000_u32)
        .map(|k| {
            let theta = (f64::from(k) + 0.5) * step;
            2.0 * PI * weight(theta) * theta.sin() * step
        })
        .sum()
}

/// Item B2, `cone_integrates_on_the_sphere`: fails when the weight is normalized on the plane,
/// jumps at the rim or reaches past 3 degrees.
///
/// On the axis the weight is `1 / (2 pi (1 - sin a / a))` with `a = 3` degrees: 348.4 per
/// steradian. The planar rule `3 (1 - theta / a) / (pi a^2)` integrates to 0.999863.
#[test]
fn cone_integrates_on_the_sphere() {
    let half_angle = 3.0_f64.to_radians();
    close(integral(acceptance_weight), 1.0, 1.0e-4, "spherical");
    let planar = |theta: f64| {
        if theta < half_angle {
            3.0 * (1.0 - theta / half_angle) / (PI * half_angle * half_angle)
        } else {
            0.0
        }
    };
    assert!((integral(planar) - 1.0).abs() > 1.0e-4);

    close(acceptance_weight(0.0), 348.4, 0.1, "axis");
    close(acceptance_weight(half_angle - 1.0e-9), 0.0, 1.0e-4, "rim");
    for theta in [half_angle, half_angle * 1.001, 1.0] {
        assert_eq!(
            acceptance_weight(theta).to_bits(),
            0.0_f64.to_bits(),
            "{theta}"
        );
    }
}

/// Fails when a studio rig follows the head angle, the tent does not, or a rig without
/// a head gets a ladder.
#[test]
fn a_studio_rig_has_no_head_and_the_tent_has_the_sliders() {
    let ring = sky_of(&scene(LightingPreset::RingLights));
    assert!(!ring.has_head());
    let at = |sky: &RigSky, deg| sky.with_head(deg).factor(Vec3::Y, Vec3::Y);
    same(at(&ring, 16.0), at(&ring, 0.0), "ring lights");
    assert!(at(&ring, 0.0) > 0.0);
    assert!(ladder_pairs(&Sky::Rig(ring)).is_none());

    let tent = sky_of(&scene(LightingPreset::LightTent));
    assert!(tent.has_head());
    same(at(&tent, 16.0), 0.0, "tent at 16 degrees");
    assert!(at(&tent, 0.0) > 0.0);
    let pairs = ladder_pairs(&Sky::Rig(tent.clone())).expect("a head, a ladder");
    for ((sky, head), deg) in pairs.into_iter().zip([0.0, 10.0, 16.0, 23.0, 30.0]) {
        assert_eq!(sky, Sky::Rig(tent.with_head(deg)));
        assert_eq!(head, Head::none());
    }
}

/// Fails when `open` of a leaf keeps the head, the head is applied a second time, a
/// facet of the back gives light, or a rig without a head has two numbers.
#[test]
fn the_open_light_is_the_light_without_the_head() {
    let tent = sky_of(&scene(LightingPreset::LightTent));
    let eye = at_angle(40.0);
    let read = |sky: &RigSky, dir: Vec3, down, head| {
        Sky::Rig(sky.clone()).light_toward(dir, down, Vec3::Y, eye, head)
    };
    let along = read(&tent, eye, false, Head::none());
    same(along.seen, 0.0, "seen along the eye");
    same(
        along.open,
        tent.with_head(0.0).factor(eye, eye),
        "open along the eye",
    );
    assert!(along.open > 0.0);
    let aside = read(&tent, Vec3::Y, false, Head::none());
    same(aside.open, aside.seen, "40 degrees from the eye");
    assert!(aside.seen > 0.0);
    // The head handed in is not read: a second head of 45 degrees would take this leaf.
    let handed = read(&tent, Vec3::Y, false, Head::soft(45.0));
    same(handed.seen, aside.seen, "no head of the figures'");

    let back = read(&tent, Vec3::Y, true, Head::none());
    same(back.open, 0.0, "back, open");
    same(back.seen, 0.0, "back, seen");
    let twin = read(&tent.open_back(), Vec3::Y, true, Head::none());
    same(twin.seen, aside.seen, "the back left open");

    let map = EnvironmentMap::uniform(16, 8, [1.0; 3]);
    let others = [
        sky_of(&scene(LightingPreset::RingLights)),
        sky_of(&EnvironmentSource::hdr(&map)),
    ];
    for sky in &others {
        for dir in upper(20) {
            let light = read(sky, dir, false, Head::none());
            same(light.open, light.seen, "no head");
            same(light.seen, sky.factor(dir, eye), "the factor");
        }
    }
}

/// Fails when a head gives light, under any preset whose picture has one.
#[test]
fn the_head_only_takes_light_away() {
    let mut presets = 0;
    for preset in lit_presets() {
        let sky = sky_of(&scene(preset));
        if !sky.has_head() {
            continue;
        }
        presets += 1;
        for deg in [10.0, 16.0, 30.0] {
            let sky = sky.with_head(deg);
            let mut taken = 0;
            for dir in upper(200) {
                let (seen, open) = (sky.factor(dir, Vec3::Y), sky.factor_open(dir, Vec3::Y));
                assert!(seen <= open, "{}: {seen} above {open}", preset.label());
                taken += usize::from(seen < open);
            }
            assert!(taken > 0, "{} at {deg}", preset.label());
        }
    }
    // The grading tray, the four tents and the two daylight presets.
    assert_eq!(presets, 7);
}

/// Fails when `has_head` and the renderer's lookup disagree for some preset or for a
/// map.
#[test]
fn has_head_agrees_with_the_lookup() {
    let basis = SpectralBasis::at(550.0);
    let lookup = |environment: EnvironmentSource<'_>| {
        let lights = environment.studio_lights();
        sample_environment_channel_with_basis(
            environment,
            Vec3::Y,
            550.0,
            &basis,
            lights.as_ref(),
            Vec3::Y,
        )
    };
    let follows = |environment: EnvironmentSource<'_>| {
        lookup(environment.with_head_shadow(0.0)).to_bits()
            != lookup(environment.with_head_shadow(16.0)).to_bits()
    };
    for preset in lit_presets() {
        let environment = scene(preset);
        assert_eq!(
            sky_of(&environment).has_head(),
            follows(environment),
            "{}",
            preset.label()
        );
    }
    let map = EnvironmentMap::uniform(16, 8, [1.0; 3]);
    let environment = EnvironmentSource::hdr(&map);
    assert_eq!(sky_of(&environment).has_head(), follows(environment));
}

/// Fails when the head-shadow loss under a rig is not the light the head takes, or a
/// rig without a head reports one.
///
/// Table-up the Roof returns its light to the eye, inside the head.
#[test]
fn the_head_shadow_under_the_tent_is_what_the_head_takes() {
    let ledger = view(&roof(1.54), 0.0, FACE_UP_PITCH, 48);
    let tent = sky_of(&scene(LightingPreset::LightTent));
    let records = read(
        &ledger,
        [
            (Sky::Rig(tent.clone()), Head::none()),
            (Sky::Rig(tent.with_head(0.0)), Head::none()),
        ],
    );
    let (card, off) = (&records[0], &records[1]);
    assert!(card.head_shadow_pct > 0.0);
    close(
        f64::from(card.head_shadow_pct),
        f64::from(off.brightness_pct) - f64::from(card.brightness_pct),
        1.0e-3,
        "head shadow",
    );

    let ring = Sky::Rig(sky_of(&scene(LightingPreset::RingLights)));
    let record = read(&ledger, [(ring, Head::none())]).remove(0);
    same(record.head_shadow_pct, 0.0, "a rig without a head");
}

/// Fails when a rung of a rig's ladder is read with another head angle than its own.
#[test]
fn the_ladder_of_a_rig_reads_each_rung_with_its_own_lights() {
    let ledger = view(&roof(1.54), 0.0, FACE_UP_PITCH, 48);
    let sky = Sky::Rig(sky_of(&scene(LightingPreset::LightTent)));
    let pairs = ladder_pairs(&sky).expect("a tent has a ladder");
    let ladder = HeadLadder::from_records(&read(&ledger, pairs)).expect("the ladder's pairs");
    let card = read(&ledger, [(sky, Head::none())]).remove(0);
    same(ladder.brilliance[2], card.brilliance_pct, "16 degrees");
    assert!(ladder.brilliance[0] > ladder.brilliance[2], "{ladder:?}");
}

/// Fails when the map's turn is applied twice, not at all, or in the other sense.
///
/// The lit texel is column 0 of 64 and row 8 of 32: its center has the azimuth 2.8125 degrees
/// and lies 47.8125 degrees from the zenith.
#[test]
fn the_map_turn_is_applied_once() {
    let pixels = (0..64 * 32)
        .map(|k| [if k == 8 * 64 { 100.0 } else { 0.0 }; 3])
        .collect();
    let map = EnvironmentMap::from_rgb(64, 32, pixels).expect("a full buffer");
    let turned = EnvironmentSource::hdr(&map)
        .with_hdr_rotation(EnvRotation::from_yaw(std::f32::consts::FRAC_PI_2));
    let sky = sky_of(&turned);
    let at = |azimuth: f32| {
        let (sin_t, cos_t) = 47.8125_f32.to_radians().sin_cos();
        let (sin_a, cos_a) = azimuth.to_radians().sin_cos();
        sky.factor(Vec3::new(sin_t * sin_a, cos_t, sin_t * cos_a), Vec3::Y)
    };
    assert!(at(92.8125) > 100.0, "{}", at(92.8125));
    same(at(2.8125), 0.0, "not turned");
    same(at(182.8125), 0.0, "turned twice");
}

/// Fails when the lookups of a turned uneven map do not add up to the map's light, or
/// the turn changes the paper.
///
/// The total of the map is the sum of luminance times texel solid angle; the lookups are
/// summed over 360 x 180 directions.
#[test]
fn a_turned_uneven_map_keeps_its_total() {
    let value = |k: usize| ((k % 32 * 5 + k / 32 * 3) % 7) as f32;
    let pixels = (0..32 * 16).map(|k| [value(k); 3]).collect();
    let map = EnvironmentMap::from_rgb(32, 16, pixels).expect("a full buffer");
    let edge = |k: usize, rows: f64| (PI * k as f64 / rows).cos();
    let expected: f64 = (0..32 * 16)
        .map(|k| {
            let solid = 2.0 * PI / 32.0 * (edge(k / 32, 16.0) - edge(k / 32 + 1, 16.0));
            f64::from(value(k)) * solid
        })
        .sum();

    let level = EnvironmentSource::hdr(&map);
    let sky = sky_of(&level.with_hdr_rotation(EnvRotation::from_yaw(0.7)));
    same(sky.paper, sky_of(&level).paper, "paper");
    let mut found = 0.0_f64;
    for row in 0..180_usize {
        let solid = 2.0 * PI / 360.0 * (edge(row, 180.0) - edge(row + 1, 180.0));
        let (sin_t, cos_t) = ((row as f32 + 0.5).to_radians()).sin_cos();
        for column in 0..360_u16 {
            let (sin_a, cos_a) = (f32::from(column) + 0.5).to_radians().sin_cos();
            let dir = Vec3::new(sin_t * sin_a, cos_t, sin_t * cos_a);
            found = f64::from(sky.luminance(dir, Vec3::Y)).mul_add(solid, found);
        }
    }
    close(found, expected, 0.005 * expected, "total");
}

/// Fails when a rig brighter than white paper gets a budget or an error bound, its
/// figures are clamped to 100, or light through the back counts.
///
/// The paper under the sun is about 1.07 and the disc through the cone about
/// `40000 * 6.97e-5 * 348 = 970`, so a leaf at the sun reads several hundred.
#[test]
fn bright_rig_does_not_claim_a_unit_bound() {
    let sky = sky_of(&scene(LightingPreset::DaylightSun));
    let sun = key(YAW, PITCH);
    assert!(sky.factor(sun, Vec3::Y) > 20.0);
    let pair = || (Sky::Rig(sky.clone()), Head::none());

    let leaves = [
        leaf(LeafKind::Refracted, sun, 0.4),
        leaf(LeafKind::Refracted, Vec3::X, 0.3),
        leaf(LeafKind::Glare, Vec3::X, 0.2995),
    ];
    let mut sink = BudgetSink::new(Vec3::Y, [pair()]);
    sink.cell(0, 0, &leaves, &[], &[], 0.0005);
    let record = sink.finish().records.expect("one cell").remove(0);
    assert!(record.brilliance_pct > 100.0, "{}", record.brilliance_pct);
    close(f64::from(record.unresolved_pct), 0.05, 1.0e-6, "unresolved");
    assert!(record.budget.is_none());
    assert!(record.error_bound_pct.is_none());

    let mut through_the_back = leaf(LeafKind::Refracted, sun, 0.4);
    through_the_back.down_facing = true;
    let mut sink = BudgetSink::new(Vec3::Y, [pair()]);
    sink.cell(0, 0, &[through_the_back], &[], &[], 0.0);
    let record = sink.finish().records.expect("one cell").remove(0);
    same(record.brilliance_pct, 0.0, "through the back");
    same(record.head_shadow_pct, 0.0, "nothing for the head to take");
}

/// The radiance times solid angle of the lookups over the upper 90 x 360 directions.
fn upper_total(sky: &RigSky) -> f64 {
    let edge = |k: u16| (PI * f64::from(k) / 180.0).cos();
    let mut total = 0.0_f64;
    for row in 0..90_u16 {
        let solid = 2.0 * PI / 360.0 * (edge(row) - edge(row + 1));
        let (sin_t, cos_t) = (f32::from(row) + 0.5).to_radians().sin_cos();
        for column in 0..360_u16 {
            let (sin_a, cos_a) = (f32::from(column) + 0.5).to_radians().sin_cos();
            let dir = Vec3::new(sin_t * sin_a, cos_t, sin_t * cos_a);
            total = f64::from(sky.luminance(dir, Vec3::Y)).mul_add(solid, total);
        }
    }
    total
}

/// Fails when the middle row of an odd-height map does not count with its
/// upper half above the horizon, when a turn changes its light, or a color loses its weight.
///
/// The rows of a 6 x 3 map span 0 to 60, 60 to 120 and 120 to 180 degrees from the zenith. The
/// total over the upper half is `2 pi (top (1 - cos 60) + middle cos 60)`; the paper is the
/// cosine-weighted mean, `top sin^2 60 + middle (1 - sin^2 60) = 3/4 top + 1/4 middle`.
#[test]
fn the_horizon_row_of_an_odd_height_counts_with_its_upper_half() {
    let map = |value: fn(usize) -> [f32; 3]| {
        let pixels = (0..6 * 3).map(value).collect();
        EnvironmentMap::from_rgb(6, 3, pixels).expect("a full buffer")
    };
    let middle = map(|k| [if (6..12).contains(&k) { 16.0 } else { 1.0 }; 3]);
    let sky = sky_of(&EnvironmentSource::hdr(&middle));
    close(
        upper_total(&sky),
        17.0 * PI,
        0.005 * 17.0 * PI,
        "middle row",
    );
    close(f64::from(sky.paper), 4.75, 0.005 * 4.75, "its paper");

    // A bright row wholly below the horizon adds nothing above it.
    let below = map(|k| [if k >= 12 { 16.0 } else { 1.0 }; 3]);
    let sky = sky_of(&EnvironmentSource::hdr(&below));
    close(upper_total(&sky), 2.0 * PI, 0.005 * 2.0 * PI, "bottom row");
    close(f64::from(sky.paper), 1.0, 0.005, "its paper");

    // Black, and lit below the horizon alone: no sky. Lit in the middle row alone: a sky.
    let black = map(|_| [0.0; 3]);
    let bottom = map(|k| [if k >= 12 { 1.0 } else { 0.0 }; 3]);
    let band = map(|k| [if (6..12).contains(&k) { 1.0 } else { 0.0 }; 3]);
    assert!(RigSky::new(&EnvironmentSource::hdr(&black)).is_none());
    assert!(RigSky::new(&EnvironmentSource::hdr(&bottom)).is_none());
    assert!(RigSky::new(&EnvironmentSource::hdr(&band)).is_some());

    // One texel on the seam: the upper half of its solid angle, `2 pi / 6 x cos 60`, and
    // `16 / 6 x 2 x (1/4) / 2 = 2/3` on paper, at every turn.
    let seam = map(|k| [if k == 6 { 16.0 } else { 0.0 }; 3]);
    let level = sky_of(&EnvironmentSource::hdr(&seam));
    close(
        f64::from(level.paper),
        2.0 / 3.0,
        0.01 * 2.0 / 3.0,
        "seam paper",
    );
    for yaw_deg in [0.0_f32, 37.0, 90.0, 213.0] {
        let rotation = EnvRotation::from_yaw(yaw_deg.to_radians());
        let sky = sky_of(&EnvironmentSource::hdr(&seam).with_hdr_rotation(rotation));
        let expected = 16.0 * PI / 6.0;
        close(upper_total(&sky), expected, 0.005 * expected, "seam total");
        same(sky.paper, level.paper, "turned paper");
    }

    // A red row has the red weight of the luminance, 0.2126.
    let red = map(|k| {
        let value = if (6..12).contains(&k) { 16.0 } else { 0.0 };
        [value, 0.0, 0.0]
    });
    let paper = 0.25 * 16.0 * 0.2126;
    let sky = sky_of(&EnvironmentSource::hdr(&red));
    close(f64::from(sky.paper), paper, 0.005 * paper, "red paper");
}
