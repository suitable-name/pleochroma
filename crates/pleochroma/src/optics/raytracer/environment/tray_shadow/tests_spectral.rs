use super::{
    TRAY_SHADOW_BANDS,
    geometry::{StoneFrame, StoneHit},
    lights::LightTable,
    photons::{
        Deposit, PHOTON_CHUNK, PhotonCtx, interface, stratified_band, trace_all_bands, trace_band,
        trace_chunk,
    },
    rng::SplitMix64,
};
use crate::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::raytracer::environment::LightingPreset,
    renderer::whitted::tint::BinnedAbsorption,
};
use glam::Vec3;
use std::io::{self, Write};

const BATCHES: usize = 64;
const INCIDENT: u64 = 40_000;
const PER_BAND: u64 = INCIDENT / TRAY_SHADOW_BANDS as u64;
const STRATIFIED_SEED: u64 = 0x7e03_8a10_65bc_2c01;
const ORACLE_SEED: u64 = 0xd043_9025_a78b_e601;
const ANGULAR_TOLERANCE: f64 = 0.03;
const HISTOGRAM_TOLERANCE: f64 = 0.02;
const SIMULTANEOUS_MULTIPLIER: f64 = 5.5;
const BINS: usize = 4;
const INDICES: [f32; TRAY_SHADOW_BANDS] = [
    1.40, 1.42, 1.44, 1.46, 1.48, 1.50, 1.52, 1.54, 1.56, 1.58, 1.60, 1.62, 1.64, 1.66, 1.68, 1.70,
    1.72, 1.74, 1.76, 1.78,
];

#[derive(Clone, Copy)]
struct Fixture {
    incidence_degrees: f64,
    wedge_degrees: f64,
    bins: [f64; BINS - 1],
}

impl Fixture {
    const fn incidence(self) -> f64 {
        self.incidence_degrees.to_radians()
    }

    const fn wedge(self) -> f64 {
        self.wedge_degrees.to_radians()
    }

    fn angles(self, index: f64) -> (f64, Option<f64>) {
        let interior = (self.incidence().sin() / index).asin();
        let sine_exit = index * (interior - self.wedge()).sin();
        let exit = (sine_exit.abs() <= 1.0).then(|| self.wedge() + sine_exit.asin());
        (interior, exit)
    }

    fn planes(self) -> [GpuFacetPlane; 6] {
        let bottom = outward(self);
        [
            GpuFacetPlane::new(Vec3::Y, -0.5),
            GpuFacetPlane::new(bottom, bottom.y * 0.5),
            GpuFacetPlane::new(Vec3::X, -2.0),
            GpuFacetPlane::new(Vec3::NEG_X, -2.0),
            GpuFacetPlane::new(Vec3::Z, -1.0),
            GpuFacetPlane::new(Vec3::NEG_Z, -1.0),
        ]
    }

    fn incident(self, x: f32) -> (Vec3, Vec3, Vec3) {
        let (sin, cos) = self.incidence().sin_cos();
        (
            Vec3::new(x, 0.5, 0.0),
            Vec3::new(
                crate::cast::f64_to_f32(sin),
                -crate::cast::f64_to_f32(cos),
                0.0,
            ),
            Vec3::Y,
        )
    }

    fn analytic(self, index: f64) -> [f64; BINS] {
        let (interior, exit) = self.angles(index);
        let Some(exit) = exit else { return [0.0; BINS] };
        let energy = (1.0 - fresnel(self.incidence(), interior, 1.0, index))
            * (1.0 - fresnel(interior - self.wedge(), exit - self.wedge(), index, 1.0));
        let landing = |x: f64| {
            let slope = self.wedge().tan();
            let tangent = interior.tan();
            let distance_y = (-slope).mul_add(x, 1.0) / slope.mul_add(tangent, 1.0);
            let hit_x = distance_y.mul_add(tangent, x);
            (2.0 - distance_y).mul_add(exit.tan(), hit_x)
        };
        let a = landing(-0.15);
        let b = landing(0.15);
        let mut previous = 0.0;
        std::array::from_fn(|bin| {
            let cdf = self
                .bins
                .get(bin)
                .map_or(1.0, |edge| ((edge - a) / (b - a)).clamp(0.0, 1.0));
            let amount = cdf - previous;
            previous = cdf;
            amount * energy
        })
    }
}

const FIXTURES: [Fixture; 3] = [
    Fixture {
        incidence_degrees: 35.0,
        wedge_degrees: 0.0,
        bins: [0.98, 1.1, 1.21],
    },
    Fixture {
        incidence_degrees: 85.0,
        wedge_degrees: 0.0,
        bins: [12.02, 12.21, 12.40],
    },
    Fixture {
        incidence_degrees: 20.0,
        wedge_degrees: -12.0,
        bins: [0.66, 0.79, 0.92],
    },
];

fn fresnel(incident: f64, transmitted: f64, ni: f64, nt: f64) -> f64 {
    let ci = incident.cos();
    let ct = transmitted.cos();
    let rs = ni.mul_add(ci, -(nt * ct)) / ni.mul_add(ci, nt * ct);
    let rp = nt.mul_add(ci, -(ni * ct)) / nt.mul_add(ci, ni * ct);
    rs.mul_add(rs, rp * rp) * 0.5
}

fn outward(fixture: Fixture) -> Vec3 {
    let (sin, cos) = fixture.wedge().sin_cos();
    Vec3::new(
        crate::cast::f64_to_f32(sin),
        -crate::cast::f64_to_f32(cos),
        0.0,
    )
}

fn degrees(dir: Vec3) -> f64 {
    f64::from(dir.x).atan2(f64::from(-dir.y)).to_degrees()
}

#[test]
fn slab_and_wedge_follow_snell_at_each_band_including_grazing_and_tir() {
    for fixture in FIXTURES {
        let normal = outward(fixture);
        let (_, incident, _) = fixture.incident(0.0);
        let (hero, _) = interface(incident, Vec3::Y, 1.0 / INDICES[0], 0.999_999);
        for index in INDICES {
            let (entry, reflected) = interface(incident, Vec3::Y, 1.0 / index, 0.999_999);
            assert!(!reflected);
            let (exit, reflected) = interface(entry, -normal, index, 0.999_999);
            let (inside, expected) = fixture.angles(f64::from(index));
            assert!((degrees(entry) - inside.to_degrees()).abs() < ANGULAR_TOLERANCE);
            assert!(!reflected, "spurious TIR at n={index}");
            assert!((degrees(exit) - expected.unwrap().to_degrees()).abs() < ANGULAR_TOLERANCE);
        }
        let (legacy, reflected) = interface(hero, -normal, INDICES[19], 0.999_999);
        assert!(
            reflected
                || (degrees(legacy)
                    - fixture
                        .angles(f64::from(INDICES[19]))
                        .1
                        .unwrap()
                        .to_degrees())
                .abs()
                    > 0.5
        );
    }
    let fixture = Fixture {
        incidence_degrees: 35.0,
        wedge_degrees: -42.0,
        bins: [0.0; 3],
    };
    let (_, incident, _) = fixture.incident(0.0);
    for index in INDICES {
        let (entry, reflected) = interface(incident, Vec3::Y, 1.0 / index, 0.999_999);
        assert!(!reflected);
        let (_, reflected) = interface(entry, -outward(fixture), index, 0.999_999);
        assert!(fixture.angles(f64::from(index)).1.is_none());
        assert!(reflected, "true TIR at n={index}");
    }
}

type Histogram = [[f64; BINS]; TRAY_SHADOW_BANDS];

fn accumulate(
    deposits: &mut Vec<Deposit>,
    histogram: &mut Histogram,
    fixture: Fixture,
    normalization: f64,
) {
    for deposit in deposits.drain(..) {
        let bin = fixture
            .bins
            .partition_point(|edge| *edge < f64::from(deposit.x));
        histogram[usize::from(deposit.band)][bin] += f64::from(deposit.weight) / normalization;
    }
}

fn batch(ctx: &PhotonCtx<'_>, fixture: Fixture, index: u64, full: bool) -> Histogram {
    let seed = if full { ORACLE_SEED } else { STRATIFIED_SEED } + index;
    let mut emission = SplitMix64::for_chunk(seed);
    let mut bands = SplitMix64::for_band(seed);
    let mut rotation = 0;
    let mut histogram = [[0.0; BINS]; TRAY_SHADOW_BANDS];
    let mut deposits = Vec::new();
    let incident = if full { PER_BAND } else { INCIDENT };
    for sample in 0..incident {
        let ray = fixture.incident(0.3_f32.mul_add(emission.next_f32(), -0.15));
        if full {
            for band in 0..TRAY_SHADOW_BANDS {
                let mut rng =
                    SplitMix64::for_path(seed, sample * TRAY_SHADOW_BANDS as u64 + band as u64);
                trace_band(ctx, ray, band, 1.0, &mut rng, &mut deposits);
            }
        } else {
            let band = stratified_band(sample, &mut rotation, &mut bands);
            let mut rng = SplitMix64::for_path(seed, sample);
            trace_band(
                ctx,
                ray,
                band,
                TRAY_SHADOW_BANDS as f32,
                &mut rng,
                &mut deposits,
            );
        }
        accumulate(&mut deposits, &mut histogram, fixture, incident as f64);
    }
    histogram
}

#[derive(Clone, Copy, Default)]
struct Summary {
    sum: f64,
    squares: f64,
}

impl Summary {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.squares = value.mul_add(value, self.squares);
    }

    fn bound(self, batches: usize) -> f64 {
        let n = batches as f64;
        let mean = self.sum / n;
        let variance = (-(n * mean)).mul_add(mean, self.squares).max(0.0) / (n - 1.0);
        SIMULTANEOUS_MULTIPLIER.mul_add((variance / n).sqrt(), mean.abs())
    }
}

const fn fixture_context<'a>(
    frame: &'a StoneFrame,
    stone: &'a StoneHit<'a>,
    table: &'a LightTable,
) -> PhotonCtx<'a> {
    PhotonCtx {
        frame,
        stone,
        table,
        n: INDICES,
        absorption: &BinnedAbsorption::NONE,
        zoned: None,
        sigma_s: 0.0,
        convex: true,
        max_bounces: 1,
        weight: 1.0,
    }
}

/// A max depth of one isolates the first transmitted branch; surface reflections travel
/// upward and reflected interior rays have no transmission branch in this fixture.
#[test]
fn stratified_shadow_histograms_converge_to_analytic_and_full_band_references() {
    for fixture in FIXTURES {
        let planes = fixture.planes();
        let geom = StoneGeometry::planes_only(&planes);
        let mut frame = StoneFrame::new(geom).expect("fixture stone");
        frame.plane_y = -1.5;
        let stone = StoneHit::new(geom);
        let table = LightTable::emission(LightingPreset::IsoHemisphere, 0.0, 0.0);
        let ctx = fixture_context(&frame, &stone, &table);
        let analytic = INDICES.map(|index| fixture.analytic(f64::from(index)));
        let mut summaries = [[[[Summary::default(); 3]; BINS]; TRAY_SHADOW_BANDS]; 2];
        for index in 0..BATCHES as u64 {
            let sampled = batch(&ctx, fixture, index, false);
            let full = batch(&ctx, fixture, index, true);
            for band in 0..TRAY_SHADOW_BANDS {
                for bin in 0..BINS {
                    let truth = analytic[band][bin];
                    let errors = [
                        sampled[band][bin] - truth,
                        full[band][bin] - truth,
                        sampled[band][bin] - full[band][bin],
                    ];
                    for (reference, error) in errors.into_iter().enumerate() {
                        summaries[1][band][bin][reference].add(error);
                        if index < BATCHES as u64 / 2 {
                            summaries[0][band][bin][reference].add(error);
                        }
                    }
                    if truth == 0.0 {
                        assert!(sampled[band][bin].abs() <= 1e-8 && full[band][bin].abs() <= 1e-8);
                    }
                }
            }
        }
        let report = |index: usize, batches| {
            summaries[index]
                .into_iter()
                .flatten()
                .flatten()
                .map(|obs| obs.bound(batches))
                .fold(0.0_f64, f64::max)
        };
        let half = report(0, BATCHES / 2);
        let worst = report(1, BATCHES);
        assert!(
            worst < HISTOGRAM_TOLERANCE,
            "incidence {} wedge {} simultaneous bound {worst}",
            fixture.incidence_degrees,
            fixture.wedge_degrees
        );
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "incidence={} wedge={} batches={BATCHES} paths_per_band_per_batch={PER_BAND} half_batch_upper_error={half} worst_upper_error={worst}",
            fixture.incidence_degrees, fixture.wedge_degrees).unwrap();
    }
}

#[test]
fn full_band_oracle_is_deterministic_and_emits_physical_band_weights() {
    let planes = FIXTURES[0].planes();
    let geom = StoneGeometry::planes_only(&planes);
    let frame = StoneFrame::new(geom).unwrap();
    let stone = StoneHit::new(geom);
    let table = LightTable::emission(LightingPreset::IsoHemisphere, 0.0, 0.0);
    let mut ctx = fixture_context(&frame, &stone, &table);
    ctx.n.fill(1.0);
    let run = || {
        let mut out = Vec::new();
        trace_all_bands(&ctx, ORACLE_SEED, 1_000, &mut out);
        out.into_iter()
            .map(|d| (d.x.to_bits(), d.z.to_bits(), d.band, d.weight.to_bits()))
            .collect::<Vec<_>>()
    };
    let trace = run();
    assert_eq!(trace, run());
    assert_ne!(trace.len(), 0);
    assert_eq!(trace.len() % TRAY_SHADOW_BANDS, 0);
    for point in trace.as_chunks::<TRAY_SHADOW_BANDS>().0 {
        for (band, &(x, z, actual, weight)) in point.iter().enumerate() {
            assert_eq!(usize::from(actual), band);
            assert_eq!((x, z, weight), (point[0].0, point[0].1, 1.0_f32.to_bits()));
        }
    }
}

#[test]
fn production_shadow_sampler_deposits_one_weighted_band_per_oracle_landing() {
    const INCIDENT_SAMPLES: u64 = 4_001;
    let planes = FIXTURES[0].planes();
    let geom = StoneGeometry::planes_only(&planes);
    let frame = StoneFrame::new(geom).expect("fixture stone");
    let stone = StoneHit::new(geom);
    let table = LightTable::emission(LightingPreset::IsoHemisphere, 0.0, 0.0);
    let mut ctx = fixture_context(&frame, &stone, &table);
    ctx.n.fill(1.0);

    let mut oracle = Vec::new();
    trace_all_bands(&ctx, ORACLE_SEED, INCIDENT_SAMPLES, &mut oracle);
    let mut actual = Vec::new();
    assert!(trace_chunk(
        &ctx,
        ORACLE_SEED,
        0,
        INCIDENT_SAMPLES,
        &mut actual,
        |_| false
    ));

    assert_eq!(oracle.len(), TRAY_SHADOW_BANDS * actual.len());
    assert!(actual.len() > TRAY_SHADOW_BANDS);
    let mut population = [0; TRAY_SHADOW_BANDS];
    for (sample, reference) in actual.iter().zip(oracle.as_chunks::<TRAY_SHADOW_BANDS>().0) {
        let band = usize::from(sample.band);
        population[band] += 1;
        let expected = &reference[band];
        assert_eq!(sample.band, expected.band);
        assert_eq!(
            (sample.x.to_bits(), sample.z.to_bits()),
            (expected.x.to_bits(), expected.z.to_bits()),
            "selected band {band} landed at a different point",
        );
        assert_eq!(expected.weight.to_bits(), 1.0_f32.to_bits());
        assert_eq!(
            sample.weight.to_bits(),
            (TRAY_SHADOW_BANDS as f32 * expected.weight).to_bits(),
            "selected band {band} has the wrong selection weight",
        );
    }
    assert!(
        population.into_iter().all(|count| count > 0),
        "{population:?}"
    );

    // Prefixes recover the exact source ordinal for each landing, including gaps
    // left by photons that missed the stone. The deposit must use that ordinal's slot.
    let mut prefix = Vec::new();
    let mut previous_landings = 0;
    let mut bands = SplitMix64::for_band(ORACLE_SEED);
    let mut rotation = 0;
    for ordinal in 0..4 * TRAY_SHADOW_BANDS as u64 {
        let expected_band = stratified_band(ordinal, &mut rotation, &mut bands);
        prefix.clear();
        assert!(trace_chunk(
            &ctx,
            ORACLE_SEED,
            0,
            ordinal + 1,
            &mut prefix,
            |_| false
        ));
        assert!(prefix.len() <= previous_landings + 1);
        if prefix.len() == previous_landings + 1 {
            assert_eq!(usize::from(prefix[previous_landings].band), expected_band);
        } else {
            assert_eq!(prefix.len(), previous_landings);
        }
        previous_landings = prefix.len();
    }
    assert!(previous_landings > 0);
}

#[test]
fn each_full_photon_stratum_visits_every_band_once() {
    let bands = TRAY_SHADOW_BANDS as u64;
    let mut rng = SplitMix64::for_band(ORACLE_SEED);
    let mut rotation = 0;
    let mut first_bands = [false; TRAY_SHADOW_BANDS];
    for start in (0..32 * bands).step_by(TRAY_SHADOW_BANDS) {
        let mut population = [0; TRAY_SHADOW_BANDS];
        for index in start..start + bands {
            let band = stratified_band(index, &mut rotation, &mut rng);
            population[band] += 1;
            if index == start {
                first_bands[band] = true;
            }
        }
        assert_eq!(population, [1; TRAY_SHADOW_BANDS]);
    }
    assert!(first_bands.into_iter().filter(|&seen| seen).count() > 1);
}

#[test]
fn photon_tracing_polls_at_most_every_4096_incident_samples() {
    let planes = FIXTURES[0].planes();
    let geom = StoneGeometry::planes_only(&planes);
    let frame = StoneFrame::new(geom).expect("fixture stone");
    let stone = StoneHit::new(geom);
    let table = LightTable::emission(LightingPreset::IsoHemisphere, 0.0, 0.0);
    let ctx = fixture_context(&frame, &stone, &table);
    let mut partial = Vec::new();
    let mut polls = Vec::new();
    let ready = trace_chunk(
        &ctx,
        STRATIFIED_SEED,
        0,
        4 * PHOTON_CHUNK,
        &mut partial,
        |index| {
            polls.push(index);
            index == 2 * PHOTON_CHUNK
        },
    );
    assert!(!ready);
    assert_eq!(polls, [0, PHOTON_CHUNK, 2 * PHOTON_CHUNK]);
    let mut prefix = Vec::new();
    assert!(trace_chunk(
        &ctx,
        STRATIFIED_SEED,
        0,
        2 * PHOTON_CHUNK,
        &mut prefix,
        |_| false
    ));
    assert!(!prefix.is_empty());
    assert_eq!(partial.len(), prefix.len());
    for (a, b) in partial.iter().zip(&prefix) {
        assert_eq!(
            (a.x.to_bits(), a.z.to_bits(), a.band, a.weight.to_bits()),
            (b.x.to_bits(), b.z.to_bits(), b.band, b.weight.to_bits())
        );
    }
}

#[test]
fn cavity_photons_cross_air_and_reenter_in_the_same_band() {
    let planes = FIXTURES[0].planes();
    let tools = [ToolPrimitive::ball(Vec3::ZERO, 0.25)];
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let mut frame = StoneFrame::new(geom).unwrap();
    frame.plane_y = -1.5;
    let stone = StoneHit::new(geom);
    let table = LightTable::emission(LightingPreset::IsoHemisphere, 0.0, 0.0);
    let mut ctx = fixture_context(&frame, &stone, &table);
    ctx.n.fill(1.0);
    ctx.n[7] = 1.6;
    ctx.convex = false;
    ctx.sigma_s = 1.0;
    let input = (Vec3::Y * 0.5, Vec3::NEG_Y, Vec3::Y);
    let mut out = Vec::new();
    trace_band(
        &ctx,
        input,
        7,
        1.0,
        &mut SplitMix64::for_path(0, 1),
        &mut out,
    );
    assert!(out.is_empty(), "one bounce cannot cross the cavity");
    ctx.max_bounces = 3;
    for seed in 0..32 {
        trace_band(
            &ctx,
            input,
            7,
            1.0,
            &mut SplitMix64::for_path(0, seed),
            &mut out,
        );
    }
    assert!(out.len() > 8, "cavity must transmit many test photons");
    for deposit in out {
        assert_eq!(deposit.band, 7);
        assert!(deposit.x.abs().max(deposit.z.abs()) < 1e-6);
        assert!(
            (deposit.weight - (-0.5_f32).exp()).abs() < 1e-5,
            "air gap absorbed light"
        );
    }
}
