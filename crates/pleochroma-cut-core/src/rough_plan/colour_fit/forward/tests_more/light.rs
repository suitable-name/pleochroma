//! Tests of the white frame, the light model and the per-channel white levels.

use super::*;

// ---------------------------------------------------------------------------------------------
// Per-channel white levels
// ---------------------------------------------------------------------------------------------

/// The chroma codes are log-spaced, exact at 1, monotone, saturate at the ends and keep the stated
/// error everywhere inside the range.
#[test]
fn chroma_codes_are_exact_at_one_and_within_the_stated_error() {
    use super::super::{
        CHROMA_LIMIT, CHROMA_MAX_CODE, CHROMA_MAX_REL_ERROR, CHROMA_NEUTRAL, chroma_decode,
        chroma_encode, chroma_in_range,
    };
    assert_eq!(chroma_encode(1.0), CHROMA_NEUTRAL);
    assert_eq!(chroma_decode(CHROMA_NEUTRAL), 1.0);
    let mut worst = 0.0_f64;
    for k in 0..=4000 {
        let factor =
            (1.0 / CHROMA_LIMIT) * (CHROMA_LIMIT * CHROMA_LIMIT).powf(f64::from(k) / 4000.0);
        let code = chroma_encode(factor);
        assert!(code <= CHROMA_MAX_CODE, "factor {factor}");
        worst = worst.max((chroma_decode(code) / factor - 1.0).abs());
    }
    assert!(
        worst <= CHROMA_MAX_REL_ERROR,
        "worst relative error {worst} against the stated {CHROMA_MAX_REL_ERROR}"
    );
    assert!(
        worst > 0.5 * CHROMA_MAX_REL_ERROR,
        "the bound is not absurdly loose: worst {worst}"
    );
    assert!((0..CHROMA_MAX_CODE).all(|c| chroma_decode(c) < chroma_decode(c + 1)));
    assert!(chroma_decode(0).mul_add(CHROMA_LIMIT, -1.0).abs() < 1e-12);
    assert!((chroma_decode(CHROMA_MAX_CODE) / CHROMA_LIMIT - 1.0).abs() < 1e-12);
    // Outside the range the code saturates; a dead or invalid channel gets code 0.
    assert_eq!(chroma_encode(10.0), CHROMA_MAX_CODE);
    assert_eq!(chroma_encode(0.01), 0);
    assert_eq!(chroma_encode(0.0), 0);
    assert_eq!(chroma_encode(f64::NAN), 0);
    assert!(chroma_in_range(1.5) && chroma_in_range(1.0 / 1.5));
    assert!(!chroma_in_range(1.51) && !chroma_in_range(0.66) && !chroma_in_range(f64::NAN));
}

/// The docs of `forward` and `ViewRecords::mc_mean_clear` bound the
/// record-weighted mean factor of a channel by the codec range `1 / 1.5 ..= 1.5`. That holds
/// because every decodable code lies in the range, so any weighted mean of codes does too.
#[test]
fn every_chroma_code_and_so_any_weighted_mean_lies_in_the_codec_range() {
    use super::super::{CHROMA_LIMIT, CHROMA_MAX_CODE, chroma_decode, chroma_in_range};
    let slack = 1e-12;
    let (lo, hi) = (1.0 / CHROMA_LIMIT - slack, CHROMA_LIMIT + slack);
    for code in 0..=CHROMA_MAX_CODE {
        let factor = chroma_decode(code);
        assert!(
            (lo..=hi).contains(&factor),
            "code {code} decodes to {factor}"
        );
    }
    assert!(chroma_in_range(chroma_decode(0) * (1.0 + slack)));
    // A weighted mean of the two extremes, for several weights, stays inside.
    for k in 0..=10 {
        let w = f64::from(k) / 10.0;
        let mean = w.mul_add(chroma_decode(0), (1.0 - w) * chroma_decode(CHROMA_MAX_CODE));
        assert!((lo..=hi).contains(&mean), "weight {w}: mean {mean}");
    }
}

const OBLIQUE: DVec3 = DVec3::new(-60.0, 30.0, 20.0);

/// The oblique polished cube of the other tests, lit by a panel with this white frame. The cube
/// refracts the exit rays sideways by about 2 mm (20 pixels), so the light a path finds differs
/// from the light at the pixel it started from by the panel's gradient over that shift.
fn oblique_with(frame: WhiteFrame, threads: usize) -> Fixture {
    let pose = ortho_pose(OBLIQUE);
    let mut fixture = cube_fixture(OBLIQUE, 1.5, 1.0);
    fixture.options.samples = 64;
    fixture.options.threads = threads;
    fixture.rig.lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(frame)],
    );
    fixture
}

/// A panel that is redder to the right, bluer to the left and greener downwards.
fn coloured_panel(c: usize, x: f64, y: f64) -> f32 {
    pleochroma::cast::f64_to_f32(match c {
        0 => 0.8 + 0.4 * x / 200.0,
        1 => 0.9 + 0.2 * y / 200.0,
        _ => 1.2 - 0.4 * x / 200.0,
    })
}

/// The relative differences of channel `c` of two predictions at the pixels usable in both.
fn channel_differences(a: &ForwardRecords, b: &ForwardRecords, alpha: f64, c: usize) -> Vec<f64> {
    let pa = evaluate(a, &|_, _| alpha);
    let pb = evaluate(b, &|_, _| alpha);
    pa[0]
        .rgb
        .iter()
        .zip(&pb[0].rgb)
        .zip(pa[0].valid.iter().zip(&pb[0].valid))
        .filter(|(_, (in_a, in_b))| **in_a && **in_b)
        .map(|((x, y), _)| f64::from(x[c]) / f64::from(y[c]) - 1.0)
        .collect()
}

/// A colored panel gradient is reproduced per channel: channel `c` of a trace under the colored
/// frame equals channel `c` of a trace under the grey frame that holds only channel `c`'s levels,
/// to the quantisation of the chroma codes, with and without absorption. A grey reduction (the
/// mean of the channels) is more than a percent off in the red channel, so the test would fail
/// under it. The result is bitwise the same for any thread count, and survives the cache.
#[test]
fn a_coloured_panel_gradient_is_reproduced_per_channel() {
    use super::super::CHROMA_MAX_REL_ERROR;
    let coloured = oblique_with(graded_frame(coloured_panel), 2).trace();
    assert!(
        !coloured.views[0].chroma.is_empty(),
        "a colored panel stores color codes"
    );
    assert_eq!(
        coloured.views[0].chroma.len(),
        3 * coloured.views[0].record_count()
    );
    for c in 0..3 {
        let reference = oblique_with(graded_frame(|_, x, y| coloured_panel(c, x, y)), 2).trace();
        assert_eq!(reference.views[0].chroma, [] as [u8; 0]);
        for alpha in [0.0, 0.1] {
            let differences = channel_differences(&coloured, &reference, alpha, c);
            assert!(differences.len() >= 16, "{} pixels", differences.len());
            let worst = differences.iter().fold(0.0_f64, |m, d| m.max(d.abs()));
            // Half a code step in the one channel (0.16 percent) plus the f32 weights; the
            // reference's own cluster merge is the same.
            assert!(
                worst < 2.5 * CHROMA_MAX_REL_ERROR,
                "channel {c}, alpha {alpha}: worst relative difference {worst}"
            );
        }
    }

    // The grey reduction (the mean of the channels) misses the red channel by more than a percent,
    // so the colored frame is really tested.
    let grey_mean = oblique_with(
        graded_frame(|_, x, y| {
            (coloured_panel(0, x, y) + coloured_panel(1, x, y) + coloured_panel(2, x, y)) / 3.0
        }),
        2,
    )
    .trace();
    assert_eq!(grey_mean.views[0].chroma, [] as [u8; 0]);
    let worst_grey = channel_differences(&coloured, &grey_mean, 0.0, 0)
        .iter()
        .fold(0.0_f64, |m, d| m.max(d.abs()));
    assert!(
        worst_grey > 0.01,
        "the gray reduction would differ from the red channel by {worst_grey}"
    );

    // Determinism for 1, 4 and 16 threads, and the cache round trip with color codes.
    for threads in [1, 4, 16] {
        let again = oblique_with(graded_frame(coloured_panel), threads).trace();
        assert_eq!(again.views, coloured.views, "{threads} threads");
    }
    let bytes = cache::encode(&coloured, 5);
    let decoded = cache::decode(&bytes, 5).expect("a valid cache file");
    assert_eq!(decoded.views, coloured.views);
    assert_ne!(decoded.views[0].chroma, [] as [u8; 0]);

    // The store checks the color codes.
    let mut broken = coloured.views[0].clone();
    assert!(broken.check_offsets(1, 16).is_ok());
    broken.chroma.pop();
    assert!(broken.check_offsets(1, 16).is_err(), "a short chroma store");
    broken.chroma.push(255);
    assert!(broken.check_offsets(1, 16).is_err(), "a code out of range");
}

/// A grey panel (even one whose brightness varies) stores no color codes and gives equal
/// channels, exactly the grey model; a panel whose color varies by less than the quantisation is
/// stored as grey and agrees with it to well within that bound.
#[test]
fn a_grey_panel_is_unchanged_and_a_nearly_grey_one_stays_within_the_quantisation() {
    use super::super::CHROMA_MAX_REL_ERROR;
    let brightness = |x: f64| pleochroma::cast::f64_to_f32(0.8 + 0.4 * x / 200.0);
    let grey = oblique_with(graded_frame(|_, x, _| brightness(x)), 2).trace();
    assert_eq!(grey.views[0].chroma, [] as [u8; 0]);
    let prediction = evaluate(&grey, &|_, _| 0.1);
    let mut seen = 0;
    for (rgb, ok) in prediction[0].rgb.iter().zip(&prediction[0].valid) {
        if *ok {
            // A grey panel must give bit-identical channels (the grey model).
            let grey_pixel =
                rgb[0].to_bits() == rgb[1].to_bits() && rgb[1].to_bits() == rgb[2].to_bits();
            assert!(grey_pixel, "{rgb:?}");
            seen += 1;
        }
    }
    assert!(seen >= 16);

    // Color that changes by 0.1 percent across the photo: over the 20 pixel shift of the exit
    // light that is 0.01 percent, far below half a code step.
    let delta = [0.001_f64, 0.0, -0.001];
    let nearly = oblique_with(
        graded_frame(|c, x, _| {
            pleochroma::cast::f64_to_f32(f64::from(brightness(x)) * (1.0 + delta[c] * x / 200.0))
        }),
        2,
    )
    .trace();
    assert!(
        nearly.views[0].chroma.is_empty(),
        "below the quantisation the view is stored as gray"
    );
    for c in 0..3 {
        for alpha in [0.0, 0.1] {
            let worst = channel_differences(&nearly, &grey, alpha, c)
                .iter()
                .fold(0.0_f64, |m, d| m.max(d.abs()));
            assert!(
                worst < CHROMA_MAX_REL_ERROR,
                "channel {c}, alpha {alpha}: {worst}"
            );
        }
    }
}

/// Light whose color differs from the camera ray's own pixel by more than the stored range is
/// flagged like light from an unseen place, so the pixel is dropped instead of silently biased.
#[test]
fn light_beyond_the_chroma_range_is_flagged() {
    // Red is 1 in a band around the centre of the photo (the camera rays start at pixels 96 to
    // 104) and 0.1 outside it; the cube shifts the exit light by about 20 pixels, out of the band,
    // where red is a tenth of its own value while green and blue are unchanged: the red factor
    // against the channel mean is 0.14.
    let step = |c: usize, x: f64, _y: f64| -> f32 {
        if c == 0 && !(92.0..108.0).contains(&x) {
            0.1
        } else {
            1.0
        }
    };
    let abrupt = oblique_with(graded_frame(step), 2).trace();
    let flat = oblique_with(graded_frame(|_, _, _| 1.0), 2).trace();
    let view = &abrupt.views[0];
    assert!(
        (0..view.pixel_count()).any(|p| view.status[p] & super::super::status::FLAGGED_LIGHT != 0),
        "some pixel is dropped for its out-of-range color"
    );
    assert!(abrupt.valid_pixels() < flat.valid_pixels());
}
// ---------------------------------------------------------------------------------------------
// Light model
// ---------------------------------------------------------------------------------------------

#[test]
fn the_white_frame_is_bilinear_and_marks_unseen_exit_points() {
    // A 4 x 4 frame whose level rises along x: level = 1 + column.
    let pixels: Vec<[f32; 3]> = (0..16)
        .map(|i| {
            let v = 1.0 + (i % 4) as f32;
            [v, v, v]
        })
        .collect();
    let image =
        LinearImage::from_pixels(4, 4, pixels, crate::rough_plan::photometry::SourceKind::Raw)
            .expect("an image");
    let frame = WhiteFrame::from_corrected(&image, [1.0; 3], 4).expect("a frame");
    assert_eq!(frame.cells(), (4, 4, 1.0));
    // At a pixel centre the level is the pixel's own; halfway between centres, the mean.
    for c in 0..3 {
        assert!((frame.level_at(1.5, 2.5).unwrap()[c] - 2.0).abs() < 1e-6);
        assert!((frame.level_at(2.0, 2.5).unwrap()[c] - 2.5).abs() < 1e-6);
    }
    assert!(frame.level_at(-0.1, 1.0).is_none());
    assert!(frame.level_at(4.0, 1.0).is_none());

    // A rig whose image is the 200 x 200 default: a uniform panel level 2.
    let pose = ortho_pose(DVec3::new(-100.0, 0.0, 0.0));
    let uniform = WhiteFrame::from_levels([200, 200], 1.0, 200, 200, vec![[2.0; 3]; 200 * 200])
        .expect("a frame");
    let lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(uniform)],
    );
    let rig = RigProfile::new("rig", vec![pose], 1.5);
    let own = [2.0; 3];
    // Through the middle: the camera saw that panel point, so the ratio is 1.
    let seen = lighting.exit_light(&rig, 0, DVec3::ZERO, DVec3::X, own);
    assert!(seen.ratio.iter().all(|r| (r - 1.0).abs() < 1e-9) && !seen.flagged);
    // Sideways by 40 mm: that panel point projects outside the 20 mm wide image: flagged mean.
    let unseen = lighting.exit_light(&rig, 0, DVec3::new(0.0, 40.0, 0.0), DVec3::X, own);
    assert!(unseen.ratio.iter().all(|r| (r - 1.0).abs() < 1e-9) && unseen.flagged);
    // Away from the panel and past its edge: dark.
    assert_eq!(
        lighting
            .exit_light(&rig, 0, DVec3::ZERO, -DVec3::X, own)
            .ratio,
        [0.0; 3]
    );
    assert_eq!(
        lighting
            .exit_light(&rig, 0, DVec3::new(0.0, 500.0, 0.0), DVec3::X, own)
            .ratio,
        [0.0; 3]
    );
    // A dead channel at the camera ray's own pixel leaves no defined transmittance: dark.
    assert_eq!(
        lighting
            .exit_light(&rig, 0, DVec3::ZERO, DVec3::X, [2.0, 0.0, 2.0])
            .ratio,
        [0.0; 3]
    );
}

/// A 200 x 200 white frame (one cell per photo pixel) whose three channels are `level(c, x, y)`.
fn graded_frame(level: impl Fn(usize, f64, f64) -> f32) -> WhiteFrame {
    let cells: Vec<[f32; 3]> = (0..200 * 200)
        .map(|i| {
            let (x, y) = (f64::from(i % 200) + 0.5, f64::from(i / 200) + 0.5);
            [level(0, x, y), level(1, x, y), level(2, x, y)]
        })
        .collect();
    WhiteFrame::from_levels([200, 200], 1.0, 200, 200, cells).expect("a frame")
}

/// The exit ratio is taken per channel: with a panel that is redder on the right and bluer on the
/// left, the ratio of each channel is that channel's own level at the exit point over its level at
/// the camera ray's pixel. The photo point `(u, v)` of the panel is the pixel the camera
/// ray started from, and the exit ray through it reaches the panel at pixel `(u + 20, v)`.
#[test]
fn the_exit_ratio_follows_each_channel_of_the_white_frame() {
    let pose = ortho_pose(DVec3::new(-100.0, 0.0, 0.0));
    // The red level rises 0.4 across the photo, the blue falls by 0.4, the green stays 1.
    let ramp = |c: usize, x: f64, _y: f64| {
        pleochroma::cast::f64_to_f32(match c {
            0 => 0.8 + 0.4 * x / 200.0,
            2 => 1.2 - 0.4 * x / 200.0,
            _ => 1.0,
        })
    };
    let frame = graded_frame(ramp);
    let lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(frame)],
    );
    let rig = RigProfile::new("rig", vec![pose.clone()], 1.5);
    // An exit ray from the origin parallel to the view axis hits the panel at the pixel the camera
    // sees the origin at; one displaced by 1 mm sideways hits it 10 pixels away (10 px/mm).
    let (own_pixel, other_pixel) = {
        let centre = pose.project(DVec3::ZERO).expect("the origin is in view");
        let shifted = pose
            .project(DVec3::new(0.0, 1.0, 0.0))
            .expect("the shifted point is in view");
        (centre, shifted)
    };
    let own = lighting.own_level(0, own_pixel);
    let light = lighting.exit_light(&rig, 0, DVec3::new(0.0, 1.0, 0.0), DVec3::X, own);
    assert!(!light.flagged);
    for (c, &ratio) in light.ratio.iter().enumerate() {
        let at = |x: f64| f64::from(ramp(c, x, 0.0));
        let expected = at(other_pixel.x) / at(own_pixel.x);
        assert!(
            (ratio - expected).abs() < 1e-5,
            "channel {c}: {ratio} against {expected}"
        );
    }
    let [red, green, blue] = light.ratio;
    assert!(
        (red - 1.0) * (blue - 1.0) < 0.0 && (green - 1.0).abs() < 1e-9,
        "red and blue move in opposite directions, green stays: {:?}",
        light.ratio
    );
}

#[test]
fn a_mostly_unseen_pixel_is_dropped_for_its_lambertian_light() {
    // The panel level image covers only a small part of the photo: every exit point that the
    // camera never saw gets the mean level and is flagged, so the pixel is dropped.
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.5);
    let mut pose = ortho_pose(DVec3::new(-100.0, 0.0, 0.0));
    // A photo of 50 x 50 pixels only, whose principal point lies at (100, 100) outside it: the
    // traced pixels around (100, 100) are outside this frame, so their own level is the mean and
    // the exit is flagged. The frame is of the size of the camera image, as it must be.
    pose.image_size = [50, 50];
    fixture.rig.rig.views[0].image_size = [50, 50];
    let tiny =
        WhiteFrame::from_levels([50, 50], 1.0, 50, 50, vec![[1.0; 3]; 50 * 50]).expect("a frame");
    fixture.rig.lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(tiny)],
    );
    let records = fixture.trace();
    let view = &records.views[0];
    assert!(
        (0..view.pixel_count()).all(|p| view.status[p] & super::super::status::FLAGGED_LIGHT != 0)
    );
    assert_eq!(records.valid_pixels(), 0);
}

/// A white frame of another photo size than the view's camera image would be read at the
/// wrong pixels without any message: the trace refuses it.
#[test]
fn a_white_frame_of_another_size_than_the_camera_image_is_refused() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.5);
    let pose = ortho_pose(DVec3::new(-100.0, 0.0, 0.0));
    let small =
        WhiteFrame::from_levels([50, 50], 1.0, 50, 50, vec![[1.0; 3]; 50 * 50]).expect("a frame");
    fixture.rig.lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(small)],
    );
    let result = trace_rig(&fixture.input(), &AtomicBool::new(false), &mut |_| {});
    assert!(
        matches!(result, Err(super::super::ForwardError::BadLighting(ref text)) if text.contains("50x50")),
        "{result:?}"
    );
    // A frame of the camera's size, or none, passes.
    let fitting =
        WhiteFrame::from_levels([200, 200], 4.0, 50, 50, vec![[1.0; 3]; 50 * 50]).expect("a frame");
    fixture.rig.lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![Some(fitting)],
    );
    fixture.rig.validate_for_views(&[0]).expect("sizes agree");
    fixture.rig.lighting = RigLighting::backlight(
        vec![super::super::PanelGeom::facing_camera(
            &pose,
            200.0,
            [400.0, 400.0],
        )],
        vec![None],
    );
    fixture
        .rig
        .validate_for_views(&[0])
        .expect("nothing to check");
}

/// A holder between the camera and the stone hides the stone: the camera ray ends at the
/// holder and no pixel has records, where the same rig without the holder traces them.
#[test]
fn a_holder_in_front_of_the_stone_makes_the_pixels_dark() {
    let position = DVec3::new(-100.0, 0.0, 0.0);
    let open = cube_fixture(position, 1.5, 1.0);
    let open_records = open.trace();
    assert!(mean_channel(&open_records, 0.0, 0) > 0.8);

    let mut hidden = cube_fixture(position, 1.5, 1.0);
    // A box across the whole view, 50 mm in front of the cube (the camera is 100 mm away).
    let holder = box_mesh(DVec3::new(2.0, 20.0, 20.0))
        .expect("a box")
        .translated(DVec3::new(-50.0, 0.0, 0.0))
        .expect("a moved box");
    hidden.rig.lighting.holder = Some(holder);
    let records = hidden.trace();
    let view = &records.views[0];
    for p in 0..view.pixel_count() {
        assert!(
            view.pixel_records(p, 0, records.spectral.traced_bins)
                .is_empty(),
            "pixel {p} sees the holder, not the stone"
        );
    }
}
