//! Artifact checks for the optical lesson's one still and its diagnostics.

use super::SMALL_STILL_SIZE;
use image::{DynamicImage, ImageDecoder, codecs::png::PngDecoder};
use pleochroma::{color::ColorSpace, renderer::optical_overlay::OpticalPresentation};
use pleochroma_editor::optical_view::{export::{CompanionScene, companion_text}, legend::draw_legend};
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

/// The lesson leaves Brilliance and Fire selected after demonstrating each layer.
pub const LESSON_LAYERS: [bool; 4] = [false, false, true, true];

/// Checks that the newly reported diagnostic still has a matching, meaningful PNG and legend.
///
/// The caller starts in an empty output folder and waits for the export to finish. The expected
/// companion comes from the requested settings and live camera before the export starts.
///
/// # Errors
///
/// The output set, the PNG or its companion is missing, malformed or differs from the request.
pub fn verify(folder: &Path, status: &str, scene: &CompanionScene<'_>, pose: [f32; 2]) -> Result<(), String> {
    let (png, text) = diagnostic_pair(folder, status)?;
    let style = scene.optical_diagnostics.ok_or("The lesson did not request any optical layers.")?;
    verify_png(&png, style)?;
    let [width, height] = SMALL_STILL_SIZE;
    let expected = companion_text(scene, Some(pose), width, height, style);
    let mut actual = String::new();
    File::open(text).map_err(|_| "Could not open the diagnostic companion.")?
        .take(u64::try_from(expected.len() + 1).map_err(|_| "Diagnostic legend length overflowed.")?)
        .read_to_string(&mut actual).map_err(|_| "The diagnostic companion is not readable text.")?;
    if actual != expected {
        return Err("The diagnostic companion does not describe the requested still.".into());
    }
    Ok(())
}

fn diagnostic_pair(folder: &Path, status: &str) -> Result<(PathBuf, PathBuf), String> {
    let mut png = None;
    let mut legend = None;
    for entry in fs::read_dir(folder).map_err(|_| "Could not read the diagnostic output folder.")? {
        let entry = entry.map_err(|_| "Could not read a diagnostic output entry.")?;
        let path = entry.path();
        if !entry.file_type().map_err(|_| "Could not identify a diagnostic output entry.")?.is_file() {
            return Err("The diagnostic output folder contains an unexpected entry.".into());
        }
        let destination = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
            &mut png
        } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
            && path.file_stem().is_some_and(|stem| {
                Path::new(stem).extension().is_some_and(|ext| ext == "optical")
            })
        {
            &mut legend
        } else {
            return Err("The diagnostic output folder contains an unexpected file.".into());
        };
        if destination.replace(path).is_some() {
            return Err("The diagnostic export wrote more than one PNG or companion.".into());
        }
    }
    let png = png.ok_or("The diagnostic PNG is missing.")?;
    let legend = legend.ok_or("The diagnostic companion is missing.")?;
    if legend != png.with_extension("optical.txt") {
        return Err("The diagnostic PNG and companion have different names.".into());
    }
    let reported = status.strip_prefix("Exported to ").map(Path::new)
        .ok_or("The export did not report a finished picture.")?;
    if reported != png.as_path() && (!reported.is_absolute()
        || std::env::current_dir().map_err(|_| "Could not identify the lesson working directory.")?.join(&png) != reported)
    {
        return Err("The reported export path does not match the diagnostic PNG.".into());
    }
    Ok((png, legend))
}

fn verify_png(path: &Path, style: OpticalPresentation) -> Result<(), String> {
    let file = File::open(path).map_err(|_| "Could not open the diagnostic PNG.")?;
    let decoder = PngDecoder::new(BufReader::new(file)).map_err(|_| "The diagnostic PNG could not be decoded.")?;
    let [width, height] = SMALL_STILL_SIZE;
    if decoder.dimensions() != (width, height) {
        return Err("The diagnostic PNG has the wrong dimensions for the requested still.".into());
    }
    let actual = DynamicImage::from_decoder(decoder)
        .map_err(|_| "The diagnostic PNG could not be decoded.")?.into_rgba8();
    let mut marked = vec![0_u8; width as usize * height as usize * 4];
    draw_legend(&mut marked, [width, height], style, ColorSpace::Srgb, true)?;
    let mut expected_marks = 0;
    let mut reference_pixel = None;
    let mut picture_pixels = 0;
    let (legend_pixels, _) = marked.as_chunks::<4>();
    let (picture, _) = actual.as_raw().as_chunks::<4>();
    for (want, got) in legend_pixels.iter().zip(picture) {
        if want[3] == 255 {
            expected_marks += 1;
            if want != got {
                return Err("The diagnostic PNG does not carry the requested drawn legend.".into());
            }
        } else if let Some(first) = reference_pixel {
            picture_pixels += usize::from(&got[..3] != first);
        } else {
            reference_pixel = Some(&got[..3]);
        }
    }
    if expected_marks == 0 || picture_pixels < 16 {
        return Err("The diagnostic PNG lacks a legend or rendered picture content.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CompanionScene, LESSON_LAYERS, OpticalPresentation, SMALL_STILL_SIZE, verify};
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use pleochroma::{color::ColorSpace, optics::raytracer::LightingPreset};
    use pleochroma_editor::optical_view::{export::companion_text, legend::draw_legend};
    use std::{fs, path::Path};

    const POSE: [f32; 2] = [0.35, 0.75];

    fn request() -> CompanionScene<'static> {
        CompanionScene {
            optical_diagnostics: Some(OpticalPresentation {
                layers: LESSON_LAYERS,
                ..OpticalPresentation::default()
            }),
            material_name: "Diamond",
            lighting_preset: LightingPreset::LightTent,
            has_hdr: false,
            head_shadow_deg: 16.0,
            distance: 4.0,
            frosted: false,
            energy_computed: true,
        }
    }

    fn png(path: &Path, size: [u32; 2], style: Option<OpticalPresentation>) {
        let [width, height] = size;
        let mut rgba = [97, 103, 158, 255].repeat(width as usize * height as usize);
        let (pixels, _) = rgba.as_chunks_mut::<4>();
        for pixel in pixels.iter_mut().skip(1).take(16) {
            pixel[0] = 88;
        }
        if let Some(style) = style {
            draw_legend(&mut rgba, size, style, ColorSpace::Srgb, true).expect("draw the test legend");
        }
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes).write_image(&rgba, width, height, ExtendedColorType::Rgba8)
            .expect("encode a real test PNG");
        fs::write(path, bytes).expect("write the test PNG");
    }

    fn legend(path: &Path, scene: &CompanionScene<'_>, pose: [f32; 2]) {
        let [width, height] = SMALL_STILL_SIZE;
        let text = companion_text(scene, Some(pose), width, height, scene.optical_diagnostics.unwrap());
        fs::write(path, text).expect("write the test legend");
    }

    #[test]
    fn the_diagnostic_still_requires_the_reported_same_name_pair() {
        let folder = tempfile::tempdir().unwrap();
        let image = folder.path().join("stone.png");
        let text = image.with_extension("optical.txt");
        let status = format!("Exported to {}", image.display());
        let scene = request();
        png(&image, SMALL_STILL_SIZE, scene.optical_diagnostics);
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic companion is missing.");
        let other = folder.path().join("another.optical.txt");
        legend(&other, &scene, POSE);
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic PNG and companion have different names.");
        fs::rename(other, &text).unwrap();
        assert_eq!(verify(folder.path(), &status, &scene, POSE), Ok(()));
        assert_eq!(verify(folder.path(), "Exported to another.png", &scene, POSE).unwrap_err(),
                   "The reported export path does not match the diagnostic PNG.");
        fs::remove_file(image).unwrap();
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic PNG is missing.");
    }

    #[test]
    fn same_named_files_must_have_the_requested_real_size_and_legend() {
        let folder = tempfile::tempdir().unwrap();
        let image = folder.path().join("stone.png");
        let text = image.with_extension("optical.txt");
        let status = format!("Exported to {}", image.display());
        let scene = request();
        legend(&text, &scene, POSE);
        png(&image, [128, 128], None);
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic PNG has the wrong dimensions for the requested still.");
        fs::write(&image, b"not a PNG").unwrap();
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic PNG could not be decoded.");
        png(&image, SMALL_STILL_SIZE, None);
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic PNG does not carry the requested drawn legend.");
        png(&image, SMALL_STILL_SIZE, scene.optical_diagnostics);
        legend(&text, &scene, [0.0, 0.0]);
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic companion does not describe the requested still.");
        fs::write(&text, b"not a legend").unwrap();
        assert_eq!(verify(folder.path(), &status, &scene, POSE).unwrap_err(),
                   "The diagnostic companion does not describe the requested still.");
    }
}
