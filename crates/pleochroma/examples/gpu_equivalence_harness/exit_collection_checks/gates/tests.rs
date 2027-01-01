use super::*;

fn fixture() -> (Vec<DVec3>, Vec<bool>) {
    let mask: Vec<_> = (0..PIXELS)
        .map(|p| {
            let (x, y) = (p % SIZE, p / SIZE);
            (8..24).contains(&x) && (8..24).contains(&y)
        })
        .collect();
    let expected = mask
        .iter()
        .map(|&on| {
            if on {
                DVec3::new(0.7, 1.0, 0.4)
            } else {
                DVec3::ZERO
            }
        })
        .collect();
    (expected, mask)
}

fn exact(frame: &[DVec3]) -> Vec<Vec<DVec3>> {
    vec![frame.to_vec(); BATCHES]
}

fn expect(gates: &[Gate; 4], id: &str, verdict: Verdict) {
    let gate = gates.iter().find(|gate| gate.id == id).unwrap();
    assert_eq!(gate.verdict, verdict, "{gate:?}");
}

#[test]
fn rejects_both_dark_estimators_and_independent_x_or_z_loss() {
    let (bright, stone) = fixture();
    let cpu = exact(&bright);
    let mut gpu_branching = bright.clone();
    for xyz in &mut gpu_branching {
        xyz.y = 0.0;
    }
    let mut gpu_collection = gpu_branching.clone();
    let first = stone.iter().position(|&on| on).unwrap();
    gpu_collection[first].x += 0.01;
    assert!(sensitive(&gpu_branching, &gpu_collection, &stone));
    for gpu in [&gpu_branching, &gpu_collection] {
        let verdicts = accuracy(gpu, &cpu, &stone).unwrap();
        expect(&verdicts, "aggregate_xyz", Verdict::Fail);
        expect(&verdicts, "tail", Verdict::Fail);
    }
    for component in [0, 2] {
        let mut bad = bright.clone();
        for xyz in &mut bad {
            xyz[component] *= 0.9;
        }
        let verdicts = accuracy(&bad, &cpu, &stone).unwrap();
        expect(&verdicts, "aggregate_xyz", Verdict::Fail);
    }
}

#[test]
fn rejects_off_stone_only_switch_local_outliers_and_coherent_region_bias() {
    let (bright, stone) = fixture();
    let cpu = exact(&bright);
    let mut gpu = bright.clone();
    gpu[0].x += 1.0;
    assert!(!sensitive(&bright, &gpu, &stone));
    let first = stone.iter().position(|&on| on).unwrap();
    gpu[first].z += 1.0;
    let verdicts = accuracy(&gpu, &cpu, &stone).unwrap();
    expect(&verdicts, "max_pixel_xyz", Verdict::Fail);
    let mut biased = bright;
    for (p, xyz) in biased.iter_mut().enumerate() {
        if region(p) == 1 {
            xyz.x *= 1.07;
        }
    }
    let verdicts = accuracy(&biased, &cpu, &stone).unwrap();
    expect(&verdicts, "aggregate_xyz", Verdict::Pass);
    expect(&verdicts, "spatial_xyz", Verdict::Fail);
}

#[test]
fn validates_each_operand_full_frame_and_coverage_before_reduction() {
    let (bright, stone) = fixture();
    let cpu = exact(&bright);
    assert!(accuracy(&bright[..PIXELS - 1], &cpu, &stone).is_err());
    assert!(accuracy(&bright, &cpu[..BATCHES - 1], &stone).is_err());
    assert!(accuracy(&bright, &cpu, &vec![false; PIXELS]).is_err());
    for component in 0..3 {
        let mut bad = bright.clone();
        bad[0][component] = f64::NAN;
        let error = accuracy(&bad, &cpu, &stone).unwrap_err();
        assert!(error.contains(&format!("GPU: pixel 0, XYZ component {component}")));
        let error = accuracy(&bright, &exact(&bad), &stone).unwrap_err();
        assert!(error.contains(&format!("CPU batch 0: pixel 0, XYZ component {component}")));
    }
}

fn seeded_batch(expected: &[DVec3], seed: u32, amplitude: f64) -> Vec<DVec3> {
    use pleochroma::optics::raytracer::hash_u32;
    expected
        .iter()
        .enumerate()
        .map(|(pixel, &xyz)| {
            let stream = hash_u32(seed ^ u32::try_from(pixel).expect("a pixel index fits u32"));
            let mut noise = 0.0;
            for sample in 0..SPP_PER_BATCH {
                let draw = hash_u32(stream.wrapping_add(sample.wrapping_mul(0x9E37_79B9)));
                noise += f64::from(draw) / f64::from(u32::MAX) - 0.5;
            }
            xyz * (1.0 + amplitude * noise / f64::from(SPP_PER_BATCH))
        })
        .collect()
}

#[test]
fn accepts_verified_exact_and_independent_seeded_means_and_reports_insufficient_precision() {
    use pleochroma::optics::raytracer::hash_u32;
    let (expected, stone) = fixture();
    let exact_verdicts = accuracy(&expected, &exact(&expected), &stone).unwrap();
    assert!(
        exact_verdicts
            .iter()
            .all(|gate| gate.verdict == Verdict::Pass),
        "{exact_verdicts:?}"
    );
    let independent_frames = |root, amplitude| {
        (0..BATCHES_U32)
            .map(|batch| seeded_batch(&expected, hash_u32(root ^ batch), amplitude))
            .collect::<Vec<_>>()
    };
    let cpu = independent_frames(0x4A7C_159E, 0.25);
    let gpu_samples = independent_frames(0xB529_7A4D, 0.25);
    let mut gpu = vec![DVec3::ZERO; PIXELS];
    for frame in gpu_samples {
        for (sum, value) in gpu.iter_mut().zip(frame) {
            *sum += value / BATCHES as f64;
        }
    }
    let verdicts = accuracy(&gpu, &cpu, &stone).unwrap();
    assert!(
        verdicts.iter().all(|gate| gate.verdict == Verdict::Pass),
        "{verdicts:?}"
    );

    let imprecise: Vec<_> = (0..BATCHES)
        .map(|batch| {
            expected
                .iter()
                .map(|&xyz| xyz * if batch % 2 == 0 { 0.75 } else { 1.25 })
                .collect()
        })
        .collect();
    let verdicts = accuracy(&expected, &imprecise, &stone).unwrap();
    expect(&verdicts, "aggregate_xyz", Verdict::Inconclusive);
}

#[test]
fn rejects_missing_work_and_silent_estimator_path_or_class_fallback() {
    let path = FramePath::Megakernel;
    let estimator = Estimator::ExitCollection;
    let good = FrameDispatch {
        path: path.clone(),
        estimator,
        pipeline_class: 1,
        tuples: 99,
    };
    assert!(validate_execution(std::slice::from_ref(&good), &path, 1, estimator, 99).is_ok());
    assert!(validate_execution(&[], &path, 1, estimator, 99).is_err());
    for altered in [
        FrameDispatch {
            estimator: Estimator::Branching,
            ..good.clone()
        },
        FrameDispatch {
            path: FramePath::LegacyWavefront,
            ..good.clone()
        },
        FrameDispatch {
            pipeline_class: 0,
            ..good.clone()
        },
        FrameDispatch { tuples: 98, ..good },
    ] {
        assert!(validate_execution(&[altered], &path, 1, estimator, 99).is_err());
    }
}
