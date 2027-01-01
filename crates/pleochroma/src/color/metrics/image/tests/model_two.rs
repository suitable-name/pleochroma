//! The image on the ledger's chain. One class per sample, shares and means over the hits
//! and the energies.

use pleochroma_vault::test_designs::TestDesign;

use super::super::{
    super::{image_types::RayDetail, ledger::test_stones::library},
    add_sample, *,
};
use crate::{
    color::metrics::{ExtinctionReason, OPTICAL_MODEL_VERSION},
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
};

/// A request over `planes` under the Grading tray.
fn request<'a>(
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    size: u32,
    samples: u32,
) -> OpticalImageRequest<'a> {
    OpticalImageRequest {
        camera,
        width: size,
        height: size,
        samples,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(planes),
        finishes: &[],
        material,
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
        want_fire: true,
        want_scintillation: false,
        pose: None,
    }
}

fn camera() -> Camera {
    Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera")
}

/// Fails when a sample of model 2 is stored under another number.
#[test]
fn the_optical_model_is_version_two() {
    assert_eq!(OPTICAL_MODEL_VERSION, 2);
}

/// A pixel's shares, Fire mean and energies divide by its hits.
///
/// Hand numbers: 4 hits in the classes 1, 1, 2, 0; a spread sum of 6 degrees; energies of 1
/// and 0.5. Fails while the denominator is `hits * modes`, which halves every number.
#[test]
fn the_means_of_a_pixel_divide_by_its_hits() {
    let pixel = OpticalPixel {
        hits: 4,
        classes: [1, 1, 2, 0],
        fire_sum_deg: 6.0,
        energy_brilliance: 1.0,
        energy_glare: 0.5,
        ..OpticalPixel::default()
    };
    let shares = [0.25_f32, 0.25, 0.5, 0.0];
    assert_eq!(
        pixel.fractions().map(f32::to_bits),
        shares.map(f32::to_bits)
    );
    assert_eq!(pixel.fire_deg().to_bits(), 1.5_f32.to_bits());
    assert_eq!(pixel.brilliance_energy().to_bits(), 0.25_f32.to_bits());
    assert_eq!(pixel.glare_energy().to_bits(), 0.125_f32.to_bits());
    let empty = OpticalPixel::default().fractions();
    assert_eq!(empty.map(f32::to_bits), [0; 4]);
}

/// Every sample that meets the stone is counted in exactly one class, one that is not
/// finite in the unclassified one, and its Fire is rejected.
///
/// Fails when such a sample is left out, so that the classes no longer add up to the hits.
#[test]
fn every_class_of_sample_counts_one_hit() {
    let mut pixel = OpticalPixel::default();
    let classes = [
        SampleClass::Window,
        SampleClass::Extinct(ExtinctionReason::BounceBudget),
        SampleClass::Lit,
        SampleClass::Unclassified,
    ];
    for (class, spread_deg) in classes.into_iter().zip([Some(0.5), None, Some(1.5), None]) {
        let sample = ImageSample {
            class,
            detail: RayDetail::default(),
            energy_brilliance: 0.25,
            energy_glare: 0.125,
            spread_deg,
            lightness: None,
        };
        add_sample(&mut pixel, &sample, true);
    }
    assert_eq!(pixel.hits, 4);
    assert_eq!(pixel.classes, [1, 1, 1, 1]);
    assert_eq!((pixel.fire_qualified, pixel.fire_rejected), (2, 2));
    assert_eq!(pixel.fire_sum_deg.to_bits(), 2.0_f32.to_bits());
    assert_eq!(pixel.energy_brilliance.to_bits(), 1.0_f32.to_bits());
    assert_eq!(pixel.energy_glare.to_bits(), 0.5_f32.to_bits());
}

/// A birefringent stone has one class per sample, the sum of both rays' leaves.
///
/// Fails when each mode is counted, which gives twice the samples.
#[test]
fn a_birefringent_pixel_has_one_class_per_sample() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let (camera, material) = (camera(), GemMaterial::sapphire());
    let image =
        evaluate_optical_image(&request(&camera, &planes, &material, 24, 4), || false).unwrap();
    assert!(image.energy_computed);
    let mut full = 0;
    for pixel in &image.pixels {
        assert_eq!(pixel.classes.iter().sum::<u32>(), pixel.hits);
        full += u32::from(pixel.hits == 4);
    }
    assert!(full > 50, "pixels wholly on the stone: {full}");
    assert_eq!(image.total.classes.iter().sum::<u32>(), image.total.hits);
}

/// On a library design every pixel's shares add up to one and its Fire mean is the sum
/// over its hits.
///
/// Fails while the denominator is `hits * modes`.
#[test]
fn the_fractions_of_a_birefringent_pixel_sum_to_one() {
    let Some(planes) = library(TestDesign::RoundTrichecker12) else {
        return;
    };
    let (camera, material) = (camera(), GemMaterial::sapphire());
    let image =
        evaluate_optical_image(&request(&camera, &planes, &material, 32, 2), || false).unwrap();
    let mut hit = 0;
    for pixel in image.pixels.iter().filter(|p| p.hits > 0) {
        hit += 1;
        let sum: f32 = pixel.fractions().iter().sum();
        assert!((sum - 1.0).abs() < 1.0e-6, "{sum}");
        let mean = pixel.fire_sum_deg / pixel.hits as f32;
        assert_eq!(pixel.fire_deg().to_bits(), mean.to_bits());
    }
    assert!(hit > 100, "{hit}");
    assert!(image.total.fire_qualified > 0 && image.total.fire_sum_deg > 0.0);
}

/// The sampler never words a sample as a side exit.
///
/// Fails when light that leaves sideways is worded as a side exit.
#[test]
fn no_pixel_reports_side_exit() {
    let stones = [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ];
    let material = GemMaterial::diamond();
    let mut dark = 0;
    for planes in &stones {
        for pitch in [0.2_f32, 0.7, 1.2] {
            let camera = Camera::new(0.6, pitch, 2.4, 42.0).expect("a fixed pose is a camera");
            let r = request(&camera, planes, &material, 32, 1);
            let image = evaluate_optical_image(&r, || false).unwrap();
            for pixel in image.pixels.iter().filter(|p| p.hits > 0) {
                assert_ne!(pixel.centre.reason, ExtinctionReason::SideExit);
                // A dark sample keeps the facet it met.
                assert!(pixel.centre.entry_facet.is_some());
                dark += u32::from(pixel.centre.reason != ExtinctionReason::None);
            }
        }
    }
    assert!(dark > 0, "no dark sample was seen at all");
}
