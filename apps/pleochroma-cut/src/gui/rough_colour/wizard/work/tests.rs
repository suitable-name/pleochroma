//! Tests of the window-free wizard work: view files, cached views, the mask note, the
//! exclusion mask and the camera and backlight calibration.

use super::*;
use crate::gui::rough_colour::wizard::{
    test_fixtures::{cube, cube_at, image, one_view_rig},
    view_model::{BACKLIGHT_NAMES, CAMERA_NAMES},
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::photometry::MAX_PHOTO_PIXELS;
use pleochroma_cut_test_support::markdown::Page;

#[test]
fn a_new_mask_is_empty() {
    let mut painted = PixelMask::new(2, 2).expect("a small mask");
    assert_eq!((painted.width(), painted.height()), (2, 2));
    assert_eq!(painted.clear_count(), 4);

    painted.set_user(1, 1, true);
    let cleared = PixelMask::cleared_like(&painted);
    assert_eq!((cleared.width(), cleared.height()), (2, 2));
    assert_eq!(cleared.clear_count(), 4);
}

#[test]
fn a_view_is_complete_with_a_stone_and_a_white_frame() {
    let mut files = ViewFiles::default();
    assert!(!files.is_complete());
    files.stone = Some(PathBuf::from("a.png"));
    assert!(!files.is_complete());
    files.white.push(PathBuf::from("w.png"));
    assert!(files.is_complete());
}

#[test]
fn the_thirty_third_frame_is_refused() {
    let mut files = ViewFiles::default();
    let add = |files: &mut ViewFiles, dark| files.add_frame(dark, PathBuf::from("f.png"));
    for _ in 0..32 {
        assert_eq!(add(&mut files, false), Ok(()));
    }
    assert_eq!(
        add(&mut files, false),
        Err("This view already has 32 white frames. Press Clear to start again.".to_owned())
    );
    assert_eq!(files.white.len(), 32);
    for _ in 0..32 {
        assert_eq!(add(&mut files, true), Ok(()));
    }
    assert_eq!(
        add(&mut files, true),
        Err("This view already has 32 dark frames. Press Clear to start again.".to_owned())
    );
    assert_eq!(files.dark.len(), 32);
}

#[test]
fn a_frame_that_cannot_be_read_is_named() {
    let dir = tempfile::tempdir().expect("a folder");
    let white = dir.path().join("w.png");
    image::GrayImage::from_fn(32, 32, |x, y| {
        image::Luma([u8::try_from(100 + x + y).expect("below 255")])
    })
    .save(&white)
    .expect("a PNG");
    let data = cube_scene_data();
    let error = |files: &ViewFiles| {
        prepare_view(0, "A", files, &data, 3)
            .map(|_| ())
            .expect_err("the view cannot be prepared")
    };
    let mut files = ViewFiles::default();
    assert_eq!(error(&files), "A: no stone photo.");
    files.stone = Some(dir.path().join("s.png"));
    files.white = vec![dir.path().join("no-w.png")];
    let text = error(&files);
    assert!(
        text.starts_with("A: ") && text.contains("no-w.png"),
        "{text}"
    );
    files.white = vec![white];
    files.dark = vec![dir.path().join("no-d.png")];
    let text = error(&files);
    assert!(text.contains("no-d.png"), "{text}");
    assert_eq!(
        calibrate_view(&ViewFiles::default()).map(|_| ()),
        Err("no frames".to_owned())
    );
}

#[test]
fn the_wizard_text_names_the_photo_limits() {
    let section = Page::open("docs/alpha/rough-color-from-photos.md").section("Step 2: Photos");
    let sentence = format!(
        "Up to {MAX_FRAMES} frames of each kind are averaged. A photo may have up to {} megapixels.",
        MAX_PHOTO_PIXELS / 1_000_000
    );
    assert!(section.contains(&sentence), "{section}");
}

#[test]
fn a_view_from_the_cache_has_the_cached_mask_and_no_originals_behind_it() {
    let image = image(4, 3);
    let n = image.grid.width * image.grid.height;
    let view = PreparedView::from_cache(2, "Left", image);
    assert!(view.is_cached());
    assert_eq!((view.view, view.name.as_str()), (2, "Left"));
    assert_eq!(view.triangles.len(), n);
    assert!(view.white_frame.is_none() && view.white_rgb.is_none());
    assert_eq!(view.combined_mask().clear_count(), n);
    assert!((view.usable_fraction() - 1.0).abs() < 1e-12);
}

/// The scene data of a cube seen by one orthographic front view, with no holder.
fn cube_scene_data() -> SceneData {
    SceneData::new(cube(), one_view_rig(), Rigid::IDENTITY)
}

/// A cached view of the cube's front picture, its masks recomputed from `data`.
fn masked_front_view(data: &SceneData) -> PreparedView {
    let scene = data.scene().expect("a usable rig");
    let region = stone_region(&scene, 0, 0.05).expect("the cube is in the picture");
    let grid = WorkingGrid::fit(region, 40).expect("a grid");
    let n = grid.width * grid.height;
    let image = ResampledImage {
        grid,
        values: vec![[0.5; 3]; n],
        variance: vec![[0.01; 3]; n],
        coverage: vec![1.0; n],
        mask: PixelMask::new(grid.width, grid.height).expect("a small mask"),
    };
    let mut view = PreparedView::from_cache(0, "Front", image);
    let auto = mesh_flags(data, 0, &grid, 2).expect("the cube is in the picture");
    view.masks.set_auto(&view.observed.mask, auto);
    view.holder_source = data.holder.is_some();
    view
}

/// The app has no holder mesh source, so a scene built by the wizard has no holder, its masks
/// never carry `flag::HOLDER` and the mask note does not report a holder share. A scene with a
/// holder source (built by hand here) reports the share.
#[test]
fn the_mask_note_reports_a_holder_share_only_when_there_is_a_holder_source() {
    let data = cube_scene_data();
    assert!(data.holder.is_none(), "no holder source in the app");
    let view = masked_front_view(&data);
    assert!(
        view.masks
            .auto()
            .count(flag::OUTSIDE_OUTLINE | flag::EDGE_BAND)
            > 0,
        "the mask was computed"
    );
    assert_eq!(view.masks.auto().count(flag::HOLDER), 0);
    let note = view.mask_note();
    assert!(note.starts_with("Front: "), "{note}");
    assert!(!view.holder_shown(), "no source and no holder pixels");
    assert!(
        !note.contains("holder"),
        "no holder source, no share: {note}"
    );
    assert!(note.contains("your brush"), "{note}");

    let mut held = cube_scene_data();
    held.holder = Some(cube_at(2.0, DVec3::new(0.0, 0.0, 20.0)));
    let held_view = masked_front_view(&held);
    assert!(held_view.holder_shown(), "a holder source shows the holder");
    let note = held_view.mask_note();
    assert!(
        note.contains("holder "),
        "a holder source reports its share: {note}"
    );
}

/// A view restored from a plan whose cached mask carries holder pixels still reports them,
/// though the restored scene has no holder source.
#[test]
fn a_cached_mask_with_holder_pixels_still_reports_them() {
    let mut image = image(4, 3);
    image.mask.set(0, 0, flag::HOLDER);
    let view = PreparedView::from_cache(1, "Cached", image);
    assert!(
        !view.holder_source,
        "the restored scene has no holder source"
    );
    assert!(
        view.holder_shown(),
        "the cached mask's holder pixels show it"
    );
    assert!(view.mask_note().contains("holder "), "{}", view.mask_note());
}

#[test]
fn the_picture_of_a_view_is_made_once() {
    let view = PreparedView::from_cache(0, "A", image(4, 3));
    let first = Arc::clone(view.picture());
    assert!(Arc::ptr_eq(&first, view.picture()));
    let copy = view.clone();
    assert!(Arc::ptr_eq(&first, copy.picture()));
    let expected = raster::linear_image(&view.observed.values, 4, 3, 1.0);
    assert_eq!(*first, expected);
}

#[test]
fn the_exclusion_mask_upsamples_the_working_flags_and_flags_the_margin() {
    // Region [10, 30) squared at 10 working pixels: two full-resolution pixels per cell.
    let grid = WorkingGrid::fit([10, 10, 30, 30], 10).unwrap();
    assert!((grid.scale - 2.0).abs() < 1e-12);
    let mut working = PixelMask::new(grid.width, grid.height).expect("a small mask");
    working.set(0, 0, flag::EDGE_BAND);
    let photo = LinearImage::from_pixels(
        40,
        40,
        vec![[0.5; 3]; 40 * 40],
        pleochroma_cut_core::rough_plan::photometry::SourceKind::Raw,
    )
    .unwrap();
    let full = full_resolution_exclusion(&grid, &working, &photo);
    assert_eq!((full.width(), full.height()), (40, 40));
    // The flagged cell covers (10..12, 10..12); its neighbours are clear.
    for (x, y) in [(10, 10), (11, 10), (10, 11), (11, 11)] {
        assert!(full.has(x, y, flag::EDGE_BAND), "({x}, {y})");
    }
    assert!(full.is_clear(12, 10) && full.is_clear(20, 20));
    // Outside the region.
    assert!(full.has(5, 5, flag::OUTSIDE_OUTLINE));
    assert!(full.has(35, 20, flag::OUTSIDE_OUTLINE));
}

/// A frame that is mostly flat backlight with a textured stone gives the stone region's
/// compression estimate once the silhouette is masked; unmasked, the flat pixels drag the
/// robust spread to zero.
#[test]
fn the_stone_compression_estimate_ignores_the_flat_background() {
    use pleochroma_cut_core::rough_plan::photometry::{
        NoiseModel, SourceKind, estimate_stone_compression_sigma, srgb_to_linear,
    };
    let noise = NoiseModel {
        a: [1e-12; 3],
        b: [0.0; 3],
    };
    let (w, h) = (60_usize, 60_usize);
    let (x0, y0, side) = (20_usize, 20_usize, 20_usize);
    // Deterministic uniform noise of about +-3 codes in the encoded domain on the stone.
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut stone_pixels = Vec::new();
    for _ in 0..side * side {
        let mut p = [0.0_f32; 3];
        for v in &mut p {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = ((seed >> 40) as f32 / (1_u64 << 24) as f32).mul_add(2.0, -1.0);
            *v = srgb_to_linear((0.5 + unit * 3.0 / 255.0).clamp(0.0, 1.0));
        }
        stone_pixels.push(p);
    }
    let flat = srgb_to_linear(0.4);
    let mut pixels = vec![[flat; 3]; w * h];
    for y in 0..side {
        for x in 0..side {
            pixels[(y0 + y) * w + x0 + x] = stone_pixels[y * side + x];
        }
    }
    let frame = LinearImage::from_pixels(w, h, pixels, SourceKind::Rgb8).unwrap();
    let crop = LinearImage::from_pixels(side, side, stone_pixels, SourceKind::Rgb8).unwrap();
    // Everything outside the stone is flagged, as the silhouette mask does.
    let mut exclusion = PixelMask::new(w, h).expect("a small mask");
    for y in 0..h {
        for x in 0..w {
            let inside = (x0..x0 + side).contains(&x) && (y0..y0 + side).contains(&y);
            if !inside {
                exclusion.set(x, y, flag::OUTSIDE_OUTLINE);
            }
        }
    }
    let alone = estimate_stone_compression_sigma(&crop, &noise, None, 0.98).unwrap();
    let masked = estimate_stone_compression_sigma(&frame, &noise, Some(&exclusion), 0.98).unwrap();
    let unmasked = estimate_stone_compression_sigma(&frame, &noise, None, 0.98).unwrap();
    for c in 0..3 {
        assert!(alone[c] > 1e-3, "the test texture must show: {alone:?}");
        assert!(
            (masked[c] - alone[c]).abs() <= 0.1 * alone[c],
            "channel {c}: masked {} against the stone alone {}",
            masked[c],
            alone[c]
        );
        assert!(
            unmasked[c] < 0.1 * alone[c],
            "channel {c}: the unmasked estimate {} should collapse",
            unmasked[c]
        );
    }
}

#[test]
fn the_fallback_calibration_works_without_files() {
    let calibration = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0, 1.0, 1.0],
        None,
    )
    .unwrap();
    assert!(calibration.notes.iter().any(|n| n.contains("LED-B3")));
    assert!(calibration.notes.iter().any(|n| n.contains("fallback")));
}

fn raw_colour(camera_to_xyz: [[f32; 4]; 3]) -> CameraColour {
    CameraColour { camera_to_xyz }
}

#[test]
fn a_raw_photo_calibrates_from_its_own_matrix_and_a_zero_matrix_falls_back() {
    let matrix = raw_colour([
        [0.4124, 0.3576, 0.1805, 0.0],
        [0.2126, 0.7152, 0.0722, 0.0],
        [0.0193, 0.1192, 0.9505, 0.0],
    ]);
    let calibration = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        Some(&matrix),
    )
    .unwrap();
    assert!(calibration.notes.iter().any(|n| n.contains("RAW file")));
    let unknown = raw_colour([[0.0; 4]; 3]);
    let calibration = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        Some(&unknown),
    )
    .unwrap();
    assert!(calibration.notes.iter().any(|n| n.contains("sRGB matrix")));
}

#[test]
fn the_automatic_backlight_picks_an_led_from_a_white_frame() {
    let camera = CameraResponse::from_srgb();
    let backlight = BacklightSpectrum::from_led(LedKind::B5);
    let white = backlight.camera_rgb(&camera);
    let calibration =
        build_calibration(&CameraChoice::Fallback, &BacklightChoice::Auto, white, None).unwrap();
    assert!(calibration.notes[0].starts_with("Backlight: closest CIE LED is"));
}

/// The calibration notes name the response tier and the backlight fit residual, so the
/// provenance of the camera response and the quality of the backlight fit reach the user.
#[test]
fn the_calibration_notes_name_the_response_tier_and_the_backlight_fit_residual() {
    let camera = CameraResponse::from_srgb();
    let white = BacklightSpectrum::from_led(LedKind::B5).camera_rgb(&camera);
    let fit = BacklightSpectrum::closest_to_white_frame(white, &camera).unwrap();
    let calibration =
        build_calibration(&CameraChoice::Fallback, &BacklightChoice::Auto, white, None).unwrap();
    let tier = calibration.camera.tier().label();
    assert!(
        calibration
            .notes
            .iter()
            .any(|n| n == &format!("Camera response tier: {tier}.")),
        "{:?}",
        calibration.notes
    );
    let residual = format!("{:.4}", fit.residual);
    assert!(
        calibration.notes[0].contains(&format!("error {residual}.")),
        "{:?}",
        calibration.notes
    );
}

/// The response of a RAW file's camera matrix is the response built from that matrix.
#[test]
fn a_raw_matrix_response_is_the_response_of_that_camera_matrix() {
    let rows = [
        [0.4124_f32, 0.3576, 0.1805, 0.0],
        [0.2126, 0.7152, 0.0722, 0.0],
        [0.0193, 0.1192, 0.9505, 0.0],
    ];
    let colour = raw_colour(rows);
    let made = raw_matrix_response(Some(&colour)).unwrap();
    let matrix: [[f64; 3]; 3] =
        std::array::from_fn(|r| std::array::from_fn(|c| f64::from(rows[r][c])));
    let expected = CameraResponse::from_camera_to_xyz(matrix, MatrixXyzWhite::Native).unwrap();
    assert_eq!(made, expected);
    assert!(raw_matrix_response(None).is_none());
    assert!(raw_matrix_response(Some(&raw_colour([[0.0; 4]; 3]))).is_none());
}

/// A matrix that is no number costs certainty, never the calibration.
#[test]
fn a_raw_matrix_that_is_no_number_falls_back_and_never_stops_the_calibration() {
    let not_a_number = raw_colour([[f32::NAN; 4]; 3]);
    let calibration = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        Some(&not_a_number),
    )
    .unwrap();
    assert!(
        calibration
            .notes
            .iter()
            .any(|n| n.contains("sRGB matrix fallback"))
    );
    assert!(raw_matrix_response(None).is_none());
    assert!(raw_matrix_response(Some(&not_a_number)).is_none());
    assert!(raw_matrix_response(Some(&raw_colour([[0.0; 4]; 3]))).is_none());
    let rows = [
        [0.4124_f32, 0.3576, 0.1805, 0.0],
        [0.2126, 0.7152, 0.0722, 0.0],
        [0.0193, 0.1192, 0.9505, 0.0],
    ];
    let matrix: [[f64; 3]; 3] =
        std::array::from_fn(|r| std::array::from_fn(|c| f64::from(rows[r][c])));
    let expected = CameraResponse::from_camera_to_xyz(matrix, MatrixXyzWhite::Native).unwrap();
    assert_eq!(
        raw_matrix_response(Some(&raw_colour(rows))),
        Some(expected)
    );
}

/// A missing file is named before anything is read, the camera file first.
#[test]
fn a_choice_without_a_file_is_named_before_anything_is_read() {
    const CAMERA: &str = "Choose the camera file first (Choose File... under CAMERA).";
    const BACKLIGHT: &str = "Choose the backlight file first (Choose File... under BACKLIGHT).";
    let f = Some(PathBuf::from("a.csv"));
    let cases = [
        (
            CameraChoice::Curves(None),
            BacklightChoice::Auto,
            Some(CAMERA),
        ),
        (
            CameraChoice::Filters(None),
            BacklightChoice::Led(LedKind::B3),
            Some(CAMERA),
        ),
        (
            CameraChoice::Fallback,
            BacklightChoice::Csv(None),
            Some(BACKLIGHT),
        ),
        (
            CameraChoice::Curves(None),
            BacklightChoice::Csv(None),
            Some(CAMERA),
        ),
        (CameraChoice::Fallback, BacklightChoice::Auto, None),
        (
            CameraChoice::Curves(f.clone()),
            BacklightChoice::Csv(f.clone()),
            None,
        ),
        (
            CameraChoice::Filters(f),
            BacklightChoice::Led(LedKind::B3),
            None,
        ),
    ];
    for (camera, light, want) in cases {
        assert_eq!(missing_file(&camera, &light), want, "{camera:?}, {light:?}");
        if let Some(sentence) = want {
            let error = build_calibration(&camera, &light, [1.0; 3], None).unwrap_err();
            assert_eq!(error, sentence, "{camera:?}, {light:?}");
        }
    }
}

/// A list entry gives its choice, the choice gives the entry back, and only an entry that
/// takes a file keeps one.
#[test]
fn a_list_entry_and_its_choice_go_both_ways() {
    let f = Some(PathBuf::from("a.csv"));
    let cameras = [
        (0, CameraChoice::Fallback),
        (1, CameraChoice::Curves(f.clone())),
        (2, CameraChoice::Filters(f.clone())),
        (-1, CameraChoice::Fallback),
        (3, CameraChoice::Fallback),
    ];
    for (index, want) in cameras {
        let choice = CameraChoice::from_list(index, f.clone());
        assert_eq!(choice, want, "camera {index}");
        if (0..=2).contains(&index) {
            assert_eq!(choice.list_index(), index);
        }
        let file = matches!(index, 1 | 2).then(|| Path::new("a.csv"));
        assert_eq!(choice.file(), file, "camera {index}");
    }
    let lights = [
        (0, BacklightChoice::Auto),
        (1, BacklightChoice::Led(LedKind::B3)),
        (2, BacklightChoice::Csv(f.clone())),
        (-1, BacklightChoice::Auto),
        (3, BacklightChoice::Auto),
    ];
    for (index, want) in lights {
        let choice = BacklightChoice::from_list(index, LedKind::B3, f.clone());
        assert_eq!(choice, want, "backlight {index}");
        if (0..=2).contains(&index) {
            assert_eq!(choice.list_index(), index);
        }
        let file = (index == 2).then(|| Path::new("a.csv"));
        assert_eq!(choice.file(), file, "backlight {index}");
    }
    let none = CameraChoice::from_list(1, None);
    assert_eq!(none, CameraChoice::Curves(None));
    assert_eq!(none.file(), None);
}

/// Every name of the two lists stands for the choice it says, and an unknown entry is the first
/// one.
#[test]
fn every_list_entry_is_the_choice_it_names() {
    let f = Some(PathBuf::from("a.csv"));
    let taken = |file: Option<&Path>| file.map(Path::to_path_buf);
    for (index, name) in (0_i32..).zip(CAMERA_NAMES) {
        let choice = CameraChoice::from_list(index, f.clone());
        let (want, file) = match name {
            "sRGB Fallback (Least Certain)" => (CameraChoice::Fallback, None),
            "Measured Curves (CSV)" => (CameraChoice::Curves(f.clone()), f.clone()),
            "Reference Filter Set" => (CameraChoice::Filters(f.clone()), f.clone()),
            other => panic!("no choice for {other:?}"),
        };
        assert_eq!(choice, want, "{name}");
        assert_eq!(choice.list_index(), index, "{name}");
        assert_eq!(taken(choice.file()), file, "{name}");
    }
    for (index, name) in (0_i32..).zip(BACKLIGHT_NAMES) {
        let choice = BacklightChoice::from_list(index, LedKind::B5, f.clone());
        let (want, file) = match name {
            "Find from the White Frame" => (BacklightChoice::Auto, None),
            "A CIE LED Kind" => (BacklightChoice::Led(LedKind::B5), None),
            "Measured Spectrum (CSV)" => (BacklightChoice::Csv(f.clone()), f.clone()),
            other => panic!("no choice for {other:?}"),
        };
        assert_eq!(choice, want, "{name}");
        assert_eq!(choice.list_index(), index, "{name}");
        assert_eq!(taken(choice.file()), file, "{name}");
    }
    for index in [-1, 3] {
        assert_eq!(
            CameraChoice::from_list(index, f.clone()),
            CameraChoice::Fallback,
            "camera {index}"
        );
        assert_eq!(
            BacklightChoice::from_list(index, LedKind::B5, f.clone()),
            BacklightChoice::Auto,
            "backlight {index}"
        );
    }
}

#[test]
fn missing_files_and_bad_whites_are_sentences() {
    let missing = PathBuf::from("/no/such/file.csv");
    let e = build_calibration(
        &CameraChoice::Curves(Some(missing.clone())),
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        None,
    )
    .unwrap_err();
    assert!(e.starts_with("Could not read"));
    let e = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Csv(Some(missing)),
        [1.0; 3],
        None,
    )
    .unwrap_err();
    assert!(e.starts_with("Could not read"));
    let e = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Auto,
        [0.0; 3],
        None,
    )
    .unwrap_err();
    assert!(e.starts_with("Backlight from the white frame"));
}
