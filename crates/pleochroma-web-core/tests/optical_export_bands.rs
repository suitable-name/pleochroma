//! The banded Optical Diagnostics export: a picture larger than the diagnostic pixel limit is
//! cut into bands whose traced regions each fit the limit, and every traced band is drawn onto
//! its own rows of the decoded picture.

use pleochroma::{
    color::{
        ColorSpace,
        metrics::{MAX_DIAGNOSTIC_PIXELS, OpticalImage, OpticalPixel},
    },
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_web_core::optical_export::{self, ExportBand, TraceRegion};

/// A synthetic traced band: every pixel is empty except `marks` (local `(x, row)` in the
/// traced region), which are windowing returns at full coverage.
fn band_map(width: u32, region: TraceRegion, marks: &[(u32, u32)]) -> OpticalImage {
    let height = region.extent[1];
    let mut pixels = vec![OpticalPixel::default(); (width as usize) * (height as usize)];
    for &(x, y) in marks {
        let index = (y as usize) * (width as usize) + x as usize;
        let pixel = &mut pixels[index];
        pixel.hits = 4;
        pixel.classes = [4, 0, 0, 0];
    }
    OpticalImage {
        width,
        height,
        samples: 4,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        origin: region.origin,
        pixels,
        total: OpticalPixel::default(),
    }
}

/// An opaque black `width` x `height` RGBA picture, as the export's decoded PNG is.
fn opaque_picture(width: u32, height: u32) -> Vec<u8> {
    let mut rgba = vec![0_u8; (width as usize) * (height as usize) * 4];
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    rgba
}

/// The RGBA bytes of pixel `(x, y)` of a `width`-wide picture.
const fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y as usize) * (width as usize) + x as usize) * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
}

/// The windowing layer at full opacity on the neutral stone (default map mode).
const fn style() -> OpticalPresentation {
    OpticalPresentation {
        layers: [true, false, false, false],
        opacity: 1.0,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    }
}

#[test]
fn export_bands_split_a_picture_larger_than_the_diagnostic_pixel_limit() {
    let (width, height) = (1600_u32, 1200_u32);
    assert!(u64::from(width) * u64::from(height) > MAX_DIAGNOSTIC_PIXELS as u64);
    // The default export, 1600 x 1200, needs two bands: 1048576 / 1600 = 655 rows each.
    let plain = optical_export::bands(width, height).expect("the bands plan");
    assert_eq!(plain.len(), 2);
    assert_eq!(
        plain.iter().map(|band| band.rows).collect::<Vec<_>>(),
        [655, 545]
    );
    let mut next_y = 0_u32;
    for band in &plain {
        assert_eq!(band.y, next_y);
        let region = band.region(width);
        let traced = u64::from(region.extent[0]) * u64::from(region.extent[1]);
        assert!(
            traced <= MAX_DIAGNOSTIC_PIXELS as u64,
            "a band's traced region exceeds the diagnostic pixel limit: {traced}"
        );
        assert!(traced <= 655 * 1600);
        assert_eq!(region.origin, [0, band.y]);
        assert_eq!(region.extent, [width, band.rows]);
        next_y += band.rows;
    }
    assert_eq!(next_y, height);
}

/// The scintillation diamonds of the two rows at a band seam land on their own picture
/// rows, and no traced row is left over.
///
/// Hand numbers: (1, 654) and (0, 655) lie on a diagonal of period 5; a swing of 0.6 draws
/// the white-violet (217, 204, 255) with the alpha 0.6, which over black is (130, 122, 153).
#[test]
fn the_diamonds_at_a_band_seam_keep_their_picture_rows() {
    let (width, height) = (1600_u32, 1200_u32);
    let bands = optical_export::bands(width, height).expect("the bands plan");
    assert_eq!(bands[1].y, 655);
    let mut rgba = opaque_picture(width, height);
    for (band, mark) in bands.iter().zip([(1, 654), (0, 0)]) {
        let region = band.region(width);
        let mut map = band_map(width, region, &[mark]);
        map.scint_computed = true;
        let at = (mark.1 as usize) * (width as usize) + mark.0 as usize;
        map.pixels[at].scint_swing = 0.6;
        map.pixels[at].scint_poses = 5;
        let diamonds = OpticalPresentation {
            layers: [false; 4],
            scintillation: true,
            ..style()
        };
        optical_export::compose_band(
            &mut rgba,
            width,
            height,
            &map,
            diamonds,
            ColorSpace::Srgb,
            *band,
        )
        .expect("the band composes onto the picture");
    }
    assert_eq!(pixel_at(&rgba, width, 1, 654), [130, 122, 153, 255]);
    assert_eq!(pixel_at(&rgba, width, 0, 655), [130, 122, 153, 255]);
    assert_eq!(pixel_at(&rgba, width, 1, 655), [0, 0, 0, 255]);
}

#[test]
fn composing_bands_draws_each_traced_band_on_its_own_rows() {
    let (width, height) = (1600_u32, 1200_u32);
    assert!(
        u64::from(width) * u64::from(height) > MAX_DIAGNOSTIC_PIXELS as u64,
        "the picture must be larger than one diagnostic image"
    );
    let bands = optical_export::bands(width, height).expect("the bands plan");
    let mut rgba = opaque_picture(width, height);
    for (index, band) in bands.iter().enumerate() {
        let region = band.region(width);
        // Each band marks one row of its own.
        let marks = if index == 0 { [(3, 10)] } else { [(3, 5)] };
        let map = band_map(width, region, &marks);
        optical_export::compose_band(
            &mut rgba,
            width,
            height,
            &map,
            style(),
            ColorSpace::Srgb,
            *band,
        )
        .expect("the band composes onto the picture");
        drop(map);
    }
    let untouched = [0, 0, 0, 255];
    assert_ne!(
        pixel_at(&rgba, width, 3, bands[0].y + 10),
        untouched,
        "the first band draws its own row"
    );
    assert_ne!(
        pixel_at(&rgba, width, 3, bands[1].y + 5),
        untouched,
        "the second band draws its own row"
    );
    assert_eq!(
        pixel_at(&rgba, width, 3, bands[1].y + 10),
        untouched,
        "the second band draws nothing at the first band's row of its own"
    );
}

#[test]
fn export_bands_refuse_a_picture_without_a_fitting_band() {
    assert!(optical_export::bands(0, 10).is_err());
    assert!(optical_export::bands(10, 0).is_err());
    let too_wide = u32::try_from(MAX_DIAGNOSTIC_PIXELS).expect("the limit fits u32") + 1;
    assert!(optical_export::bands(too_wide, 1).is_err());
}

#[test]
fn compose_band_refuses_a_map_of_another_region() {
    let (width, height) = (64_u32, 40_u32);
    let bands = optical_export::bands(width, height).expect("the bands plan");
    assert_eq!(bands.len(), 1);
    let band: ExportBand = bands[0];
    let mut rgba = opaque_picture(width, height);
    let region = band.region(width);
    let wrong_origin = band_map(
        width,
        TraceRegion {
            origin: [0, 1],
            ..region
        },
        &[],
    );
    assert!(
        optical_export::compose_band(
            &mut rgba,
            width,
            height,
            &wrong_origin,
            style(),
            ColorSpace::Srgb,
            band,
        )
        .is_err(),
        "a map of another region must not be drawn"
    );
    let wrong_size = band_map(width, region, &[]);
    assert!(
        optical_export::compose_band(
            &mut rgba,
            width,
            height,
            &wrong_size,
            style(),
            ColorSpace::Srgb,
            ExportBand {
                rows: band.rows - 1,
                ..band
            },
        )
        .is_err(),
        "a map of another extent must not be drawn"
    );
}

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_render_pool_traces_an_export_band_in_the_whole_projection_frame() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let host = std::fs::read_to_string(root.join("host/optical.rs")).expect("host/optical.rs");
    let host = folded(&host);
    for needle in [
        "pub fn request_optical_region(",
        "tile: [left, top + y0, width, rows],",
        "image.origin = [ image.origin[0].saturating_sub(pass.origin[0]), image.origin[1].saturating_sub(pass.origin[1]), ];",
        "merged.origin = pass.origin;",
        "request_optical( &self, serial: u64, camera: [f32; 6], projection: [u32; 2], samples: u32, channels: (bool, bool), ) -> Result<(), String> { self.request_optical_region( serial, camera, projection, TraceRegion { origin: [0, 0], extent: projection, }, samples, channels, ) }",
    ] {
        assert!(
            host.contains(needle),
            "host/optical.rs lacks {needle:?}: a band is requested at its place in the whole projection frame"
        );
    }
    let worker =
        std::fs::read_to_string(root.join("worker/optical.rs")).expect("worker/optical.rs");
    let worker = folded(&worker);
    for needle in [
        "projection_size: Some(job.projection),",
        "tile_origin: Some([job.tile[0], job.tile[1]]),",
    ] {
        assert!(
            worker.contains(needle),
            "worker/optical.rs lacks {needle:?}"
        );
    }
}
