//! The representative case, the model-class case and the full matrix of recovery runs, all
//! `#[ignore]`d.

use super::*;

// ---------------------------------------------------------------------------------------------
// The representative case (run on request)
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn a_saturated_cube_recovers_its_face_up_colour_in_the_raw_tier() {
    let fit = run_recovery(RoughKind::Cube, ColourCase::UniformSaturated, Tier::Raw);
    assert_eq!(fit.n_zones, 1);
}

/// The model-class case: the bicolour with 700 cm^-1 lines (wavelength sigma 9 to 12 nm). A
/// non-negative sum of 25 nm Gaussians cannot follow such narrow lines, so the projection of the
/// truth onto the fit basis alone costs several CIEDE2000. The criterion for each prediction is
/// therefore its projection error plus the RAW limit, not the RAW limit itself: the fit may not
/// be worse than the best the model class can do by more than that. Physical spectra keep the
/// plain RAW criterion. The test prints the projection error of every prediction.
#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn narrow_line_bicolour_is_judged_against_its_projection() {
    let fit = recover(
        RoughKind::Cube,
        ColourCase::NarrowLineBicolour,
        Tier::Raw,
        true,
    );
    assert_eq!(fit.n_zones, 2);
}

// ---------------------------------------------------------------------------------------------
// The full matrix
// ---------------------------------------------------------------------------------------------

macro_rules! matrix {
    ($tier:ident: $($name:ident => ($rough:ident, $colour:ident)),+ $(,)?) => {
        $(
            #[test]
            #[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
            fn $name() {
                run_recovery(RoughKind::$rough, ColourCase::$colour, Tier::$tier);
            }
        )+
    };
}

matrix!(Raw:
    raw_cube_pale => (Cube, UniformPale),
    raw_cube_saturated => (Cube, UniformSaturated),
    raw_cube_bicolour => (Cube, Bicolour),
    raw_cube_watermelon => (Cube, WatermelonPrism),
    raw_cube_sector => (Cube, Sector),
    raw_irregular_pale => (Irregular, UniformPale),
    raw_irregular_saturated => (Irregular, UniformSaturated),
    raw_irregular_bicolour => (Irregular, Bicolour),
    raw_irregular_watermelon => (Irregular, WatermelonPrism),
    raw_irregular_sector => (Irregular, Sector),
    raw_frosted_pale => (Frosted, UniformPale),
    raw_frosted_saturated => (Frosted, UniformSaturated),
    raw_frosted_bicolour => (Frosted, Bicolour),
    raw_frosted_watermelon => (Frosted, WatermelonPrism),
    raw_frosted_sector => (Frosted, Sector),
    raw_windows_pale => (PolishedWindows, UniformPale),
    raw_windows_saturated => (PolishedWindows, UniformSaturated),
    raw_windows_bicolour => (PolishedWindows, Bicolour),
    raw_windows_watermelon => (PolishedWindows, WatermelonPrism),
    raw_windows_sector => (PolishedWindows, Sector),
    raw_holder_pale => (WithHolder, UniformPale),
    raw_holder_saturated => (WithHolder, UniformSaturated),
    raw_holder_bicolour => (WithHolder, Bicolour),
    raw_holder_watermelon => (WithHolder, WatermelonPrism),
    raw_holder_sector => (WithHolder, Sector),
    raw_immersion_pale => (Immersion, UniformPale),
    raw_immersion_saturated => (Immersion, UniformSaturated),
    raw_immersion_bicolour => (Immersion, Bicolour),
    raw_immersion_watermelon => (Immersion, WatermelonPrism),
    raw_immersion_sector => (Immersion, Sector),
);

#[cfg(feature = "photo-decode")]
matrix!(Jpeg:
    jpeg_cube_pale => (Cube, UniformPale),
    jpeg_cube_saturated => (Cube, UniformSaturated),
    jpeg_cube_bicolour => (Cube, Bicolour),
    jpeg_cube_watermelon => (Cube, WatermelonPrism),
    jpeg_cube_sector => (Cube, Sector),
    jpeg_windows_bicolour => (PolishedWindows, Bicolour),
    jpeg_immersion_bicolour => (Immersion, Bicolour),
);

macro_rules! main_tracer {
    ($($name:ident => $colour:ident),+ $(,)?) => {
        $(
            #[test]
            #[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
            fn $name() {
                run_main_tracer_recovery(ColourCase::$colour);
            }
        )+
    };
}

main_tracer!(
    main_tracer_photos_pale => UniformPale,
    main_tracer_photos_saturated => UniformSaturated,
    main_tracer_photos_bicolour => Bicolour,
    main_tracer_photos_watermelon => WatermelonPrism,
    main_tracer_photos_sector => Sector,
);
