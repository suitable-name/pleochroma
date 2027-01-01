//! Whether the GPU's mean at a pixel is what the CPU computes for the same production draws.
//! Only the ignored test reads kept samples; no test here needs a GPU.

use std::path::Path;

use glam::DVec3;
use pleochroma::optics::raytracer::Estimator;

use super::{
    gates::{self, BATCHES, BATCHES_U32, PIXELS, SIZE, SPP_PER_BATCH, Site, Verdict},
    samples::{self, Sample},
    trace::{PixelTracer, View, catalogue_material, cpu_frame, exit_scene},
};

// The harness has no tolerance for XYZ means of the same draws. The GPU traces in f32 and sums
// each batch in f32, so the last digits differ; 1 % of the larger value is far above that and
// far below the 25 % every-pixel budget the question is about.
const SAME_DRAWS_RELATIVE: f64 = 0.01;
/// The gates' absolute floor, so that two near-black means do not count as parted.
const SAME_DRAWS_FLOOR: f64 = 1e-4;
/// How many of the largest single samples are listed.
const TOP: usize = 5;

/// One sample among the largest of a pixel.
#[derive(Debug)]
struct Contribution {
    sample: usize,
    xyz: DVec3,
    /// Its part of the pixel's sum in the ranked component.
    share: f64,
}

/// The CPU's samples of one pixel set against the GPU's mean.
#[derive(Debug)]
struct Comparison {
    cpu: DVec3,
    /// `|GPU - CPU|` over the larger magnitude, per component.
    relative: DVec3,
    parted: bool,
    top: Vec<Contribution>,
    without_largest: DVec3,
}

/// The `count` largest samples in `component`, ties in sample order.
fn largest(series: &[DVec3], component: usize, count: usize) -> Vec<Contribution> {
    let sum: f64 = series.iter().map(|xyz| xyz[component]).sum();
    let mut order: Vec<usize> = (0..series.len()).collect();
    order.sort_by(|&a, &b| {
        series[b][component]
            .total_cmp(&series[a][component])
            .then(a.cmp(&b))
    });
    order
        .into_iter()
        .take(count)
        .map(|sample| Contribution {
            sample,
            xyz: series[sample],
            share: if sum == 0.0 {
                0.0
            } else {
                series[sample][component] / sum
            },
        })
        .collect()
}

/// `series` holds the CPU's XYZ of every draw in sample order and is not empty. The largest
/// samples are ranked by `component`.
fn compare(gpu: DVec3, series: &[DVec3], component: usize) -> Comparison {
    let sum: DVec3 = series.iter().copied().sum();
    let cpu = sum / series.len() as f64;
    let larger = gpu.abs().max(cpu.abs());
    let difference = (gpu - cpu).abs();
    let relative = DVec3::from_array(std::array::from_fn(|c| {
        if larger[c] == 0.0 {
            0.0
        } else {
            difference[c] / larger[c]
        }
    }));
    let agreed = (0..3)
        .all(|c| difference[c] <= SAME_DRAWS_RELATIVE.mul_add(larger[c], SAME_DRAWS_FLOOR));
    let top = largest(series, component, TOP);
    let without_largest = match top.first() {
        Some(first) if series.len() > 1 => (sum - first.xyz) / (series.len() - 1) as f64,
        _ => cpu,
    };
    Comparison {
        cpu,
        relative,
        parted: !agreed,
        top,
        without_largest,
    }
}

/// The gate's worst pixel first, then every other pixel definitely over budget.
fn pixels_to_trace(worst: (usize, usize), definite: &[(usize, usize)]) -> Vec<(usize, usize)> {
    std::iter::once(worst)
        .chain(definite.iter().copied().filter(|&(pixel, _)| pixel != worst.0))
        .collect()
}

fn scientific(v: DVec3) -> String {
    format!("[{:.6e}, {:.6e}, {:.6e}]", v.x, v.y, v.z)
}

fn print_pixel(sample: &Sample, pixel: usize, series: &[DVec3], found: &Comparison) {
    let reference: DVec3 = sample.reference.iter().map(|frame| frame[pixel]).sum();
    let first_batch: DVec3 = series.iter().take(SPP_PER_BATCH as usize).copied().sum();
    println!(
        "    GPU mean  {}\n    CPU mean  {} of the same {} draws\n    relative difference {}, parted: {}",
        scientific(sample.gpu_mean[pixel]),
        scientific(found.cpu),
        series.len(),
        scientific(found.relative),
        found.parted
    );
    println!(
        "    first batch: GPU {}, kept CPU {}, traced now {}",
        scientific(sample.gpu_paired[pixel]),
        scientific(sample.cpu_paired[pixel]),
        scientific(first_batch / f64::from(SPP_PER_BATCH))
    );
    println!("    reference mean {}", scientific(reference / BATCHES as f64));
    for one in &found.top {
        println!(
            "    sample {:>4}: XYZ {}, {:.2} % of the sum",
            one.sample,
            scientific(one.xyz),
            100.0 * one.share
        );
    }
    println!(
        "    CPU mean without the largest sample {}",
        scientific(found.without_largest)
    );
}

/// Traces the pixels of one stone and estimator whose every-pixel gate is not a pass, and
/// returns the ones where GPU and CPU part.
fn trace_probe(dir: &Path, view: &View, stone: &str, estimator: Estimator) -> Vec<String> {
    let sample = Sample::read(&samples::folder_of(dir, stone, estimator)).expect("complete samples");
    assert_eq!(
        (sample.header.stone.as_str(), sample.header.estimator.clone()),
        (stone, format!("{estimator:?}"))
    );
    let results = gates::accuracy(&sample.gpu_mean, &sample.reference, &sample.stone)
        .expect("frames the gates accept");
    let gate = results
        .iter()
        .find(|gate| gate.id == "max_pixel_xyz")
        .expect("the every-pixel gate");
    println!(
        "{stone}.{estimator:?}: {:?}, build {} (this binary {}); {}",
        gate.verdict,
        sample.header.build_id,
        pleochroma::BUILD_ID,
        gate.observations
    );
    if gate.verdict == Verdict::Pass {
        return Vec::new();
    }
    assert_eq!(sample.stone, view.stone, "the kept stone is not this scene's");
    let Site::Pixel(worst) = gate.witness.site else {
        panic!("the every-pixel gate names {:?}", gate.witness.site);
    };
    let definite = gates::definite_pixels(&sample.gpu_mean, &sample.reference, &sample.stone)
        .expect("frames the gates accept");
    let material = catalogue_material(stone).expect("catalogue stone");
    let scene = exit_scene(view, &material);
    let tracer = PixelTracer::new(&scene, estimator, None).expect("a traceable material");
    let mut parted = Vec::new();
    for (pixel, component) in pixels_to_trace((worst, gate.witness.component), &definite) {
        let mut series = Vec::new();
        tracer
            .pixel(
                u32::try_from(pixel).expect("a pixel of the image"),
                0..BATCHES_U32 * SPP_PER_BATCH,
                |_, xyz| series.push(xyz),
            )
            .expect("finite samples");
        let found = compare(sample.gpu_mean[pixel], &series, component);
        println!("  pixel {pixel}, ranked by XYZ component {component}");
        print_pixel(&sample, pixel, &series, &found);
        if found.parted {
            parted.push(format!(
                "{stone}.{estimator:?} pixel {pixel}: GPU {:?}, CPU {:?}",
                sample.gpu_mean[pixel].to_array(),
                found.cpu.to_array()
            ));
        }
    }
    parted
}

#[test]
#[ignore = "manual: reads the sample folder named by PLEOCHROMA_EXIT_SAMPLES"]
fn kept_samples_worst_pixels_are_traced_over_all_production_draws() {
    let dir = std::env::var_os(samples::VARIABLE)
        .expect("PLEOCHROMA_EXIT_SAMPLES names the sample folder");
    let view = View::fixed();
    let parted: Vec<String> = samples::PROBES
        .into_iter()
        .flat_map(|(stone, estimator)| trace_probe(Path::new(&dir), &view, stone, estimator))
        .collect();
    assert_eq!(parted, [] as [String; 0]);
}

/// Fails when a frame is no longer its pixels, a range does not use absolute sample indices,
/// or the closure misses a sample or receives another value than the mean is made of.
#[test]
fn a_cpu_frame_equals_its_pixels_and_their_samples() {
    let view = View::fixed();
    let material = catalogue_material("Diamond").expect("catalogue stone");
    let mut scene = exit_scene(&view, &material);
    (scene.width, scene.height) = (4, 4);
    for (estimator, seed) in [
        (Estimator::Branching, None),
        (Estimator::ExitCollection, Some(0x6C38_85A7)),
    ] {
        let frame = cpu_frame(&scene, estimator, seed).expect("finite frame");
        assert!(frame.iter().any(|xyz| *xyz != DVec3::ZERO));
        let tracer = PixelTracer::new(&scene, estimator, seed).expect("a traceable material");
        for (pixel, &expected) in (0..).zip(&frame) {
            let mut seen = Vec::new();
            let mean = tracer
                .pixel(pixel, 0..SPP_PER_BATCH, |sample, xyz| seen.push((sample, xyz)))
                .expect("finite samples");
            assert_eq!(mean.to_array().map(f64::to_bits), expected.to_array().map(f64::to_bits));
            assert_eq!(seen.len(), SPP_PER_BATCH as usize);
            assert!((0..).zip(&seen).all(|(index, one)| one.0 == index));
            let sum = seen.iter().fold(DVec3::ZERO, |sum, one| sum + one.1);
            assert_eq!(sum / f64::from(SPP_PER_BATCH), expected);
            let mut later = Vec::new();
            tracer
                .pixel(pixel, 100..103, |sample, xyz| later.push((sample, xyz)))
                .expect("finite samples");
            assert_eq!(later.as_slice(), &seen[100..103]);
        }
    }
}

/// Fails when a parted pixel passes (also in one component only, or non-finite), or when
/// last-digit and near-black differences count as parted.
#[test]
fn a_parted_pixel_is_found_and_an_agreeing_one_passes() {
    let series = [DVec3::new(0.2, 0.4, 0.8), DVec3::new(0.6, 0.4, 0.0)];
    let mean = DVec3::new(0.4, 0.4, 0.4);
    for (gpu, parted) in [
        (mean, false),
        (mean * 1.000_001, false),
        (mean * 1.009, false),
        (mean * 1.05, true),
        (DVec3::new(0.4, 0.4, 0.5), true),
        (DVec3::new(f64::NAN, 0.4, 0.4), true),
    ] {
        assert_eq!(compare(gpu, &series, 1).parted, parted, "{gpu:?}");
    }
    let dark = [DVec3::splat(1e-5)];
    assert!(!compare(DVec3::splat(5e-5), &dark, 0).parted);
    assert!(compare(DVec3::splat(5e-4), &dark, 0).parted);
}

/// Fails when the list is not ranked by the asked component, a tie loses its sample order,
/// a share is of another sum, or the mean without the largest sample keeps it.
#[test]
fn the_largest_contributions_of_a_series_are_listed() {
    let series: Vec<DVec3> = [1.0, 5.0, 0.0, 3.0, 5.0, 2.0]
        .into_iter()
        .map(|y| DVec3::new(10.0 - y, y, 0.0))
        .collect();
    let found = compare(DVec3::ZERO, &series, 1);
    let order: Vec<usize> = found.top.iter().map(|one| one.sample).collect();
    assert_eq!(order, [1, 4, 3, 5, 0]);
    assert_eq!(found.top[0].xyz, series[1]);
    assert_eq!(found.top[0].share.to_bits(), (5.0_f64 / 16.0).to_bits());
    assert_eq!(found.top[2].share.to_bits(), (3.0_f64 / 16.0).to_bits());
    let rest = (series.iter().copied().sum::<DVec3>() - series[1]) / 5.0;
    assert_eq!(found.without_largest, rest);
    let none = largest(&[DVec3::ZERO], 2, TOP);
    assert_eq!(none.len(), 1);
    assert_eq!(none[0].share.to_bits(), 0.0_f64.to_bits());
}

/// Fails when a pixel inside the budget is traced as definite, the definite one is missed, or
/// the worst pixel is traced twice.
#[test]
fn the_definite_pixels_follow_the_worst_one() {
    let stone: Vec<bool> = (0..PIXELS)
        .map(|p| (8..24).contains(&(p % SIZE)) && (8..24).contains(&(p / SIZE)))
        .collect();
    let frame = vec![DVec3::splat(0.5); PIXELS];
    let reference = vec![frame.clone(); BATCHES];
    let agreeing = gates::definite_pixels(&frame, &reference, &stone).expect("complete frames");
    assert_eq!(agreeing, [] as [(usize, usize); 0]);
    let (first, second) = (10 * SIZE + 10, 12 * SIZE + 12);
    let mut gpu = frame;
    gpu[first].y = 1.0;
    gpu[second].z = 2.0;
    let definite = gates::definite_pixels(&gpu, &reference, &stone).expect("complete frames");
    assert_eq!(definite, [(first, 1), (second, 2)]);
    assert_eq!(
        pixels_to_trace((second, 2), &definite),
        [(second, 2), (first, 1)]
    );
}
