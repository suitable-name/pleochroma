//! Tests of the spectral quadrature and of the record store.

use super::*;

// ---------------------------------------------------------------------------------------------
// Spectral quadrature
// ---------------------------------------------------------------------------------------------

/// Records of a 64-pixel view whose pixel 0 holds one base-zone record of `length_mm` and weight
/// 1; every other pixel is skipped.
fn single_record_records(spectral: SpectralSetup, length_mm: f32) -> ForwardRecords {
    let grid = centre_grid();
    let n = grid.width * grid.height;
    let mut status = vec![super::super::status::SKIPPED; n];
    status[0] = 0;
    let mut offsets = vec![0_u32];
    offsets.extend(std::iter::repeat_n(1_u32, n));
    ForwardRecords {
        spectral,
        n_zones: 1,
        views: vec![ViewRecords {
            view: 0,
            grid,
            status,
            samples: vec![1; n],
            mc_mean: vec![1.0; n],
            mc_variance: vec![0.0; n],
            mc_mean_clear: vec![1.0; n],
            mc_variance_clear: vec![0.0; n],
            loss: vec![PixelLoss::default(); n],
            offsets,
            stride: 2,
            records: vec![length_mm, 1.0],
            chroma: Vec::new(),
        }],
        stats: ForwardStats {
            cache: CacheStatus::NotUsed,
            samples: 1,
            max_cluster_range_mm: 0.0,
        },
    }
}

/// The transmittance of a Gaussian band at `lambda_nm`: optical depth `tau` at its peak.
fn gaussian_dip(lambda_nm: f64, centre_nm: f64, sigma_nm: f64, tau: f64) -> f64 {
    let z = (lambda_nm - centre_nm) / sigma_nm;
    (-tau * (-0.5 * z * z).exp()).exp()
}

/// The midpoint rule's error for a narrow band falls off faster than any power of the point
/// spacing `h`: for a Gaussian band inside the range it is the aliasing term
/// `2 exp(-2 pi^2 sigma^2 / h^2)` of the dip, for a band cut by the range edge the end term
/// `(h^2 / 24)` times the slope of the transmittance there (the module notes have the
/// numbers). The default grid (8 points per bin, 4.7 nm) integrates a sigma = 10 nm band of
/// optical depth 1 to better than 0.2 percent of the camera value, an interior band and one cut by
/// the range edge, and a coarser grid is worse.
///
/// The bound asserted per grid, `(h^2 / 24) tau / sigma^2`, is deliberately loose: it is the
/// curvature scale of the band, not the error of the rule, and holds with a wide margin at every
/// spacing (the limits that matter are the 0.2 percent at 8 and 32 points per bin).
#[test]
fn the_default_spectral_quadrature_resolves_a_ten_nanometre_band() {
    assert_eq!(ForwardOptions::default().spectral_sub, 8);
    let (length, sigma, tau) = (10.0_f32, 10.0_f64, 1.0_f64);
    for centre in [550.0_f64, 405.0] {
        // The 0.1 nm midpoint reference of the mean over 400 to 700 nm (flat camera and light).
        let steps = 3000_usize;
        let reference = (0..steps)
            .map(|k| gaussian_dip(0.1_f64.mul_add(k as f64 + 0.5, 400.0), centre, sigma, tau))
            .sum::<f64>()
            / steps as f64;
        let mut errors = Vec::new();
        for sub in [1_usize, 2, 8, 32] {
            let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
            fixture.options.bins = 8;
            fixture.options.spectral_sub = sub;
            let spectral = build_spectral(&fixture.input()).expect("flat spectra");
            let records = single_record_records(spectral, length);
            let predicted = evaluate(&records, &|_, lambda| {
                let z = (lambda - centre) / sigma;
                tau / f64::from(length) * (-0.5 * z * z).exp()
            });
            let value = f64::from(predicted[0].rgb[0][0]);
            let relative = (value / reference - 1.0).abs();
            // The loose curvature-scale bound, relative to the band's own transmittance.
            let h = 300.0 / (8 * sub) as f64;
            assert!(
                relative <= h * h / 24.0 * tau / (sigma * sigma) + 1e-6,
                "center {centre}, {sub} points per bin: error {relative}"
            );
            errors.push(relative);
        }
        assert!(
            errors[2] < 0.002,
            "center {centre}: sub 8 error {} (sub 1, 2, 8, 32: {errors:?})",
            errors[2]
        );
        assert!(
            errors[3] < 0.002,
            "center {centre}: sub 32 error {}",
            errors[3]
        );
        assert!(
            errors[0] > errors[2],
            "center {centre}: the coarse grid is worse ({} against {})",
            errors[0],
            errors[2]
        );
    }
}

/// A record that is not `n_zones + 1` floats long (records built by hand) is skipped, not
/// read at the wrong offsets.
#[test]
fn a_record_of_another_stride_than_the_zones_is_skipped() {
    let fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let spectral = build_spectral(&fixture.input()).expect("flat spectra");
    let mut records = single_record_records(spectral, 1.0);
    let whole = evaluate(&records, &|_, _| 0.0);
    assert!(
        (whole[0].rgb[0][0] - 1.0).abs() < 1e-5,
        "a record of weight 1 at no absorption gives 1: {:?}",
        whole[0].rgb[0]
    );
    // Three floats for one zone: the middle float would be taken for the weight.
    records.views[0].stride = 3;
    records.views[0].records = vec![1.0, 1.0, 0.0];
    let skipped = evaluate(&records, &|_, _| 0.0);
    assert_eq!(skipped[0].rgb[0], [0.0; 3]);
    assert!(skipped[0].valid[0]);
}

/// The forward model integrates the camera response over `lambda_range_nm` only, as the
/// option's documentation says. A response that has signal only below the default 400 nm gives
/// no prediction there, and the grid's own range 380 to 780 nm takes it in.
#[test]
fn the_camera_response_outside_the_wavelength_range_is_left_out() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let blue_only: [f64; GRID_LEN] = std::array::from_fn(|i| if i < 4 { 1.0 } else { 0.0 });
    fixture.camera =
        CameraResponse::from_grid([blue_only; 3], ResponseTier::Measured).expect("finite");
    assert_eq!(fixture.options.lambda_range_nm, [400.0, 700.0]);
    assert!(matches!(
        build_spectral(&fixture.input()),
        Err(super::super::ForwardError::BadSpectrum(_))
    ));
    fixture.options.lambda_range_nm = [380.0, 780.0];
    let spectral = build_spectral(&fixture.input()).expect("the grid's range sees the signal");
    for channel in 0..3 {
        let total: f64 = spectral.eval_points.iter().map(|p| p.weight[channel]).sum();
        assert!((total - 1.0).abs() < 1e-9, "channel {channel}: {total}");
    }
}

/// The level image of a calibration is its mean white frame minus its mean dark frame, and
/// frames of two sizes give the typed photometry error itself, not its `Debug` text.
#[test]
fn a_white_frame_from_a_calibration_keeps_the_photometry_error() {
    let filled = |size: usize, value: f32| {
        LinearImage::filled(size, size, [value; 3], SourceKind::Raw).expect("an image")
    };
    let noise = NoiseModel {
        a: [1e-6; 3],
        b: [1e-5; 3],
    };
    let mixed = ViewCalibration::from_parts(
        CalibrationFrames {
            white: vec![filled(4, 0.5)],
            dark: vec![filled(2, 0.1)],
        },
        noise,
    )
    .expect("each list has one size");
    assert_eq!(
        WhiteFrame::from_calibration(&mixed, [0.4; 3], 4),
        Err(super::super::ForwardError::Photometry(
            PhotometryError::SizeMismatch {
                expected: [4, 4],
                found: [2, 2],
            }
        ))
    );
    let matching = ViewCalibration::from_parts(
        CalibrationFrames {
            white: vec![filled(4, 0.5)],
            dark: vec![filled(4, 0.1)],
        },
        noise,
    )
    .expect("one size");
    let frame = WhiteFrame::from_calibration(&matching, [0.4; 3], 4).expect("a frame");
    assert_eq!(frame.cells(), (4, 4, 1.0));
    assert!(
        frame
            .levels()
            .iter()
            .flatten()
            .all(|level| (level - 1.0).abs() < 1e-6),
        "(0.5 - 0.1) over a reference of 0.4 is level 1"
    );
}

// ---------------------------------------------------------------------------------------------
// The record store
// ---------------------------------------------------------------------------------------------

/// Three views of a 10 x 10 grid with scattered masked pixels, frosted and zoned: whatever the
/// chunking, the store is a valid CSR cover, no (pixel, bin) exceeds the record budget and the
/// result is the same.
#[test]
fn the_record_store_keeps_its_invariants_for_any_chunking() {
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.6, 1.0);
    fixture.surfaces = SurfaceMap::frosted(0.15);
    fixture.zones = Some(bicolour());
    fixture.options.samples = 16;
    fixture.options.max_sample_factor = 2;
    fixture.options.max_records = 6;
    let grid = WorkingGrid::fit([95, 95, 105, 105], 10).expect("a valid region");
    let views: Vec<ViewTraceInput<'static>> = (0..3_usize)
        .map(|k| {
            let mut mask = PixelMask::new(grid.width, grid.height).expect("a small mask");
            for p in (k..grid.width * grid.height).step_by(7) {
                mask.set(p % grid.width, p / grid.width, flag::USER);
            }
            let mask: &'static PixelMask = Box::leak(Box::new(mask));
            ViewTraceInput::new(0, grid).with_mask(mask)
        })
        .collect();
    fixture.views = views;

    let mut baseline: Option<ForwardRecords> = None;
    for chunk in [1_usize, 3, 7] {
        fixture.options.chunk_pixels = chunk;
        let records = fixture.trace();
        let traced = records.spectral.traced_bins;
        for (slot, view) in records.views.iter().enumerate() {
            view.check_offsets(traced, fixture.options.max_records)
                .unwrap_or_else(|e| panic!("chunk {chunk}, view {slot}: {e}"));
            assert_eq!(view.stride, records.n_zones + 1);
            assert_eq!(view.offsets.len(), view.pixel_count() * traced + 1);
            assert_eq!(view.offsets[0], 0);
            assert_eq!(
                view.offsets.last().copied().map(|o| o as usize),
                Some(view.record_count())
            );
            for p in 0..view.pixel_count() {
                for bin in 0..traced {
                    assert!(
                        view.pixel_records(p, bin, traced).len() <= fixture.options.max_records,
                        "chunk {chunk}, view {slot}, pixel {p}"
                    );
                }
            }
            assert!(view.record_count() > 0, "the frosted cube leaves records");
        }
        match &baseline {
            None => baseline = Some(records),
            Some(first) => assert_eq!(first, &records, "chunks of {chunk} differ"),
        }
    }

    // A broken store is reported, not sliced.
    let mut broken = baseline.expect("traced").views.remove(0);
    let last = broken.offsets.len() - 1;
    broken.offsets[last] += 1;
    assert!(broken.check_offsets(1, 6).is_err(), "the cover is short");
    broken.offsets[last] -= 1;
    broken.offsets[1] = broken.offsets[last] + 1;
    assert!(broken.check_offsets(1, 6).is_err(), "the offsets decrease");
    broken.offsets.pop();
    assert!(broken.check_offsets(1, 6).is_err(), "an offset is missing");
}

/// The compact store costs `n_zones + 1` floats per record: a uniform stone 8 bytes, a bicolor
/// stone 12.
#[test]
fn records_are_stored_with_one_length_per_zone() {
    let uniform = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0).trace();
    let view = &uniform.views[0];
    assert_eq!((uniform.n_zones, view.stride), (1, 2));
    assert_eq!(view.records.len(), view.record_count() * 2);
    assert!(view.chroma.is_empty(), "a gray panel stores no color codes");

    let mut zoned = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    zoned.zones = Some(bicolour());
    let zoned = zoned.trace();
    let view = &zoned.views[0];
    assert_eq!((zoned.n_zones, view.stride), (2, 3));
    assert_eq!(view.records.len(), view.record_count() * 3);
    assert!(zoned.memory_bytes() >= view.records.len() * 4);
}

/// A dispersive stone is traced in one shared bin at the d-line index unless asked otherwise.
#[test]
fn dispersion_is_traced_in_one_bin_by_default() {
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    fixture.index = StoneIndex::Dispersion(
        pleochroma::optics::dispersion::DispersionModel::Sellmeier1 { b1: 1.2, c1: 0.01 },
    );
    fixture.options.samples = 16;
    let shared = fixture.trace();
    assert_eq!(shared.spectral.traced_bins, 1);
    assert!(shared.spectral.eval_points.iter().all(|p| p.bin == 0));
    assert_eq!(shared.spectral.eval_points.len(), 4 * 8);

    fixture.options.trace_dispersion = true;
    let per_bin = fixture.trace();
    assert_eq!(per_bin.spectral.traced_bins, 4);
    let key_per_bin = cache::cache_key(&fixture.input());
    fixture.options.trace_dispersion = false;
    assert_ne!(
        key_per_bin,
        cache::cache_key(&fixture.input()),
        "the option is part of the cache key"
    );
}
