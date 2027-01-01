//! Analytic free-flight regressions and paired work/timing evidence.

use super::*;
use crate::optics::{
    absorption::AbsorptionTensor,
    zoning::{
        FLIGHT_GEOMETRY_PASSES, Zone, ZoneAbsorption, ZoneKernel, ZoneShape, ZonedAbsorption,
    },
};
use glam::DVec3;
use std::{
    hint::black_box,
    io::{self, Write},
    time::Instant,
};

fn slab(lo: f64, hi: f64, softness: f32) -> ZonedAbsorption {
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoning = ZonedAbsorption::new(clear.clone());
    zoning.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: lo,
            offset_max: hi,
        },
        absorption: clear,
    });
    zoning.boundary_softness_mm = softness;
    assert_eq!(zoning.validate(), Ok(()));
    zoning
}

fn segment<'a>(
    k: &'a ZoneKernel,
    from: DVec3,
    to: DVec3,
    alphas: &ZoneAlphas,
    sigma: &[f64; NUM_CHANNELS],
) -> SegmentExtinction<'a> {
    SegmentExtinction::new(
        k.segment_profile(from, to),
        f64_to_f32(from.distance(to)),
        1.0,
        alphas,
        sigma,
    )
}

fn rates(hero: f32, companion: f32) -> ZoneAlphas {
    let mut alphas = [[0.0; NUM_CHANNELS]; ZONE_SLOTS];
    alphas[1][0] = hero;
    alphas[1][1] = companion;
    alphas
}

#[test]
fn thin_opaque_layer_inverts_the_cdf_and_uses_its_actual_local_density() {
    let (a, b) = (8192.0, 8194.0);
    let zoning = slab(a, b, 0.0);
    let kernel = ZoneKernel::new(&zoning);
    let alphas = rates(1e6, 5e5);
    let sigma = [0.0, 1e-5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let begin = DVec3::ZERO;
    let end = DVec3::X * 16384.0;
    let z = segment(&kernel, begin, end, &alphas, &sigma);
    let old_window = 2e-4 * end.x;
    assert!(b - a < old_window);
    let old_rate = ((b - a) / old_window) * 1e6;
    assert!((old_rate - 1e6_f64).abs() > 1e5); // averaged-window control

    for tau in [0.25, 1.5, 5.0] {
        let flight = z.invert(0, tau).expect("opaque layer event");
        assert_eq!(flight.t_model, f64_to_f32(a));
        assert_eq!(flight.local_rate[0], 1e6);
        assert!((flight.depths[0] - f64::from(tau)).abs() < 1e-12);
        let companion = 0.5_f64.mul_add(f64::from(tau), sigma[1] * (a + f64::from(tau) / 1e6));
        assert!((flight.depths[1] - companion).abs() < 1e-10);
        let expected_pdf = (5e5 + sigma[1]) * (-companion).exp();
        assert!((f64::from(flight.event_pdf(1)) - expected_pdf).abs() < 1e-7 * expected_pdf);
        let expected_weight = sigma[1] / 1e6 * (f64::from(tau) - companion).exp();
        assert!(
            (f64::from(flight.event_weight(0, 1, sigma[1])) - expected_weight).abs()
                < 1e-7 * expected_weight
        );
        assert!(((-flight.depths[0]).exp() - (-f64::from(tau)).exp()).abs() < 1e-12);
    }
    assert_eq!(z.invert(0, 0.0).expect("onset").local_rate[0], 1e6);
    assert!(z.invert(0, 2e6).is_none());
    assert!(z.invert(0, 2e6_f32.next_up()).is_none());
    assert!(z.invert(0, 2e6_f32.next_down()).is_some());

    let reversed = segment(&kernel, end, begin, &alphas, &sigma);
    let middle = DVec3::X * (a + 1.0);
    let left = segment(&kernel, begin, middle, &alphas, &sigma).full_depths();
    let right = segment(&kernel, middle, end, &alphas, &sigma).full_depths();
    for (k, full) in z.full_depths().into_iter().enumerate() {
        assert!((reversed.full_depths()[k] - full).abs() < 1e-8);
        assert!((left[k] + right[k] - full).abs() < 1e-8);
    }
}

fn smooth_mass(x: f64, width: f64) -> f64 {
    let t = 0.5_f64.mul_add(width, x) / width;
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        x
    } else {
        width * t.powi(3) * (-0.5_f64).mul_add(t, 1.0)
    }
}

#[test]
fn soft_opaque_gradient_agrees_with_a_closed_form_depth_and_derivative() {
    let (lo, hi, width) = (0.65, 0.650_03, 1e-5_f32);
    let kernel = ZoneKernel::new(&slab(lo, hi, width));
    let alphas = rates(2e6, 8e5);
    let sigma = [0.02; NUM_CHANNELS];
    let profile = segment(&kernel, DVec3::ZERO, DVec3::X, &alphas, &sigma);
    let w = f64::from(width);
    for xi in [0.15_f64, 0.25, 0.65, 0.9] {
        let x = (xi - 0.5).mul_add(w, lo);
        let mass = smooth_mass(x - lo, w) - smooth_mass(x - hi, w);
        let target = 2e6_f64.mul_add(mass, sigma[0] * x);
        let sample = profile
            .invert(0, f64_to_f32(target))
            .expect("event in soft gradient");
        let derivative = xi * xi * (-2.0_f64).mul_add(xi, 3.0);
        let hero_rate = 2e6_f64.mul_add(derivative, sigma[0]);
        let companion = 8e5_f64.mul_add(mass, sigma[1] * x);
        assert!((f64::from(sample.t_model) - x).abs() <= 4e-8);
        assert!((sample.depths[0] - target).abs() <= 4e-6 * target);
        assert!((sample.depths[1] - companion).abs() <= 4e-6 * companion);
        assert!((sample.local_rate[0] / hero_rate - 1.0).abs() < 3e-6);
    }
    assert!((profile.full_depths()[0] - 2e6_f64.mul_add(hi - lo, sigma[0])).abs() < 5e-7);
}

#[test]
fn isolated_cylindrical_contact_has_no_extinction_and_nearby_chord_does() {
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoning = ZonedAbsorption::new(clear.clone());
    zoning.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            r_in: 0.0,
            r_out: 1.0,
        },
        absorption: clear,
    });
    let kernel = ZoneKernel::new(&zoning);
    let alpha = rates(1e6, 5e5);
    for y in [1.0, 1.0 - 1e-10] {
        let start = DVec3::new(-2.0, y, 0.0);
        let end = DVec3::new(2.0, y, 0.0);
        let z = segment(&kernel, start, end, &alpha, &[0.0; NUM_CHANNELS]);
        let chord = 2.0 * ((1.0_f64 - y) * (1.0 + y)).sqrt();
        assert!((-chord).mul_add(1e6, z.full_depths()[0]).abs() < 5e-8);
        if chord == 0.0 {
            assert!(z.invert(0, 0.0).is_none());
        } else {
            let event = z.invert(0, 1.0).expect("positive chord");
            assert_eq!(event.local_rate[0], 1e6);
            assert!((event.depths[1] - 0.5).abs() < 1e-10);
        }
    }
}

#[test]
fn lawful_tiny_event_rates_and_opaque_survival_do_not_use_probability_floors() {
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let kernel = ZoneKernel::new(&ZonedAbsorption::new(clear));
    let sigma = [1e-14; NUM_CHANNELS];
    let alpha = [[0.0; NUM_CHANNELS]; ZONE_SLOTS];
    let z = segment(&kernel, DVec3::ZERO, DVec3::X * 1e15, &alpha, &sigma);
    let flight = z.invert(0, 0.5).expect("finite positive optical depth");
    assert_eq!(flight.event_weight(0, 0, sigma[0]), 1.0);
    let true_pdf = sigma[0] * (-0.5_f64).exp();
    assert!((f64::from(flight.event_pdf(0)) / true_pdf - 1.0).abs() < 1e-7);
    let mut opaque = [200.0; NUM_CHANNELS];
    opaque[1] = 202.0;
    let (ratio, pdf) = survival_weights(opaque, 0, 1);
    assert_eq!(pdf, 0.0);
    assert!((ratio - (-2.0_f32).exp()).abs() < 2e-8);
}

fn reference_batch(kernel: &ZoneKernel, n: u32) -> (f64, u32, [usize; 2]) {
    let mut passes = 0;
    let mut output = 0.0;
    for i in 0..n {
        let target = 0.25_f64.mul_add(f64::from(i % 12), 0.25);
        let mut depth = |t| {
            passes += 1;
            kernel.lengths(DVec3::ZERO, DVec3::X * t)[1] * 1e6
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        let whole = depth(hi);
        assert!(whole > target);
        for _ in 0..48 {
            let mid = f64::midpoint(lo, hi);
            if depth(mid) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let event = f64::midpoint(lo, hi);
        output += 0.5_f64.mul_add(depth(event), event);
    }
    (black_box(output), passes, [0; 2])
}

fn prepared_batch(kernel: &ZoneKernel, n: u32) -> (f64, u32, [usize; 2]) {
    let before = FLIGHT_GEOMETRY_PASSES.with(std::cell::Cell::get);
    let (mut output, mut peak) = (0.0, [0; 2]);
    let alphas = rates(1e6, 5e5);
    for i in 0..n {
        let z = segment(kernel, DVec3::ZERO, DVec3::X, &alphas, &[0.0; NUM_CHANNELS]);
        let target = 0.25_f64.mul_add(f64::from(i % 12), 0.25);
        let sample = z.invert(0, f64_to_f32(target)).expect("opaque event");
        for (high, bytes) in peak.iter_mut().zip(z.storage_bytes()) {
            *high = (*high).max(bytes);
        }
        output += f64::from(sample.t_model) + sample.depths[1];
    }
    (
        black_box(output),
        FLIGHT_GEOMETRY_PASSES.with(std::cell::Cell::get) - before,
        peak,
    )
}

fn report(out: &mut impl Write, label: &str, cold: u128, times: [u128; 7]) -> io::Result<()> {
    let mut ordered = times;
    ordered.sort_unstable();
    let median = ordered[3];
    let mut deviations = ordered.map(|time| time.abs_diff(median));
    deviations.sort_unstable();
    writeln!(
        out,
        "{label} cold_ns={cold} warm_ns={times:?} median={median} range={}..{} mad={}",
        ordered[0], ordered[6], deviations[3]
    )
}

#[test]
fn free_flight_uses_one_geometry_pass_and_reports_seven_warm_pairs() -> io::Result<()> {
    const FLIGHTS: u32 = 128;
    let zoning = slab(0.65, 0.650_05, 0.0);
    let timed = |runner: fn(&ZoneKernel, u32) -> (f64, u32, [usize; 2]),
                 warm: Option<&ZoneKernel>| {
        let start = Instant::now();
        let fresh = warm.is_none().then(|| ZoneKernel::new(&zoning));
        let chosen = warm.or(fresh.as_ref()).expect("a warm or a fresh kernel");
        let measured = runner(black_box(chosen), FLIGHTS);
        (measured, start.elapsed().as_nanos())
    };
    let ((reference, old_passes, old_peak), old_cold) = timed(reference_batch, None);
    let ((current, new_passes, new_peak), new_cold) = timed(prepared_batch, None);
    assert!((reference - current).abs() < 1e-5);
    assert_eq!(old_passes, FLIGHTS * 50);
    assert_eq!(new_passes, FLIGHTS);
    let kernel = ZoneKernel::new(&zoning);
    black_box(prepared_batch(&kernel, FLIGHTS));
    black_box(reference_batch(&kernel, FLIGHTS));
    let mut paired = [(0, 0); 7];
    for (i, dst) in paired.iter_mut().enumerate() {
        let (old, new) = if i.is_multiple_of(2) {
            let new = timed(prepared_batch, Some(&kernel));
            (timed(reference_batch, Some(&kernel)), new)
        } else {
            let old = timed(reference_batch, Some(&kernel));
            (old, timed(prepared_batch, Some(&kernel)))
        };
        assert!((old.0.0 - new.0.0).abs() < 1e-5);
        assert_eq!((old.0.1, new.0.1), (old_passes, new_passes));
        assert_eq!((old.0.2, new.0.2), (old_peak, new_peak));
        *dst = (old.1, new.1);
    }
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "zoned_flight flights={FLIGHTS} geometry_passes={old_passes}/{new_passes}         peak_live_and_reserved_buffer_bytes={old_peak:?}/{new_peak:?} debug_assertions={} target={} cpu_only=true",
        cfg!(debug_assertions),
        std::env::consts::ARCH
    )?;
    report(&mut out, "reference", old_cold, paired.map(|p| p.0))?;
    report(&mut out, "profile", new_cold, paired.map(|p| p.1))
}
