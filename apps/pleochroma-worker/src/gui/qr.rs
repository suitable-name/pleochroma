//! Draws a pairing link as a QR code image.
//!
//! Black modules on white with the four-module quiet zone the standard asks for, always
//! [`TARGET_PIXELS`] pixels a side. A link of any length (version 11 at about 217 characters is
//! 61 modules a side, a longer one has more) rarely fits a whole number of pixels per module, so
//! the picture is drawn by area: a pixel that a module edge cuts gets the matching gray, and
//! every module is exactly as wide as the next. The dialog shows the image with smooth scaling.
//! Error correction level M: a link of about 217 characters fits version 11, which a phone
//! camera reads comfortably from a screen.
//!
//! The text is a pairing link and so a secret: nothing here logs it, and no type here
//! implements `Debug`.

use qrcode::{Color, EcLevel, QrCode};

/// The quiet zone around the code, in modules (the standard asks for four).
const QUIET_MODULES: usize = 4;

/// The side of the picture, in pixels. It is twice the size the dialog shows it at, so a screen
/// at a scale factor of two still maps one image pixel to one screen pixel.
pub const TARGET_PIXELS: usize = 552;

/// A QR code as a square RGBA bitmap.
pub struct QrBitmap {
    /// The side of the square, in pixels.
    pub side: u32,
    /// `side * side * 4` bytes, row by row: gray from black to white, opaque.
    pub rgba: Vec<u8>,
}

/// The modules that cover pixel `pixel` of one axis, with how much of the pixel each covers.
///
/// Units: a pixel is `total` long and a module `side` long, so the overlaps are whole numbers
/// and the weights of one pixel add up to `total`.
fn covering(pixel: usize, total: usize, side: usize) -> impl Iterator<Item = (usize, usize)> {
    let start = pixel * total;
    let end = start + total;
    (start / side..=(end - 1) / side).map(move |module| {
        let lo = start.max(module * side);
        let hi = end.min((module + 1) * side);
        (module, hi - lo)
    })
}

/// Renders `text` as a QR code at error correction level M.
///
/// Returns `None` when the text does not fit the largest code.
#[must_use]
pub fn render(text: &str) -> Option<QrBitmap> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let modules = code.width();
    let colors = code.to_colors();
    let total = modules + 2 * QUIET_MODULES;
    let side = TARGET_PIXELS;
    let dark = |mx: usize, my: usize| {
        let inside = (QUIET_MODULES..QUIET_MODULES + modules).contains(&mx)
            && (QUIET_MODULES..QUIET_MODULES + modules).contains(&my);
        inside && colors[(my - QUIET_MODULES) * modules + (mx - QUIET_MODULES)] == Color::Dark
    };
    let full = total * total;
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let mut covered = 0_usize;
            for (my, wy) in covering(y, total, side) {
                for (mx, wx) in covering(x, total, side) {
                    if dark(mx, my) {
                        covered += wx * wy;
                    }
                }
            }
            // `covered` is at most `full`, so the gray is 0 to 255.
            let gray = u8::try_from(255 - 255 * covered / full).ok()?;
            rgba.extend_from_slice(&[gray, gray, gray, 255]);
        }
    }
    Some(QrBitmap {
        side: u32::try_from(side).ok()?,
        rgba,
    })
}

/// A Slint image of the QR code for `text`, or `None` when it does not fit.
#[must_use]
pub fn image(text: &str) -> Option<slint::Image> {
    let bitmap = render(text)?;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(bitmap.side, bitmap.side);
    buffer.make_mut_bytes().copy_from_slice(&bitmap.rgba);
    Some(slint::Image::from_rgba8(buffer))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link of the size the coordinator makes: three addresses and a 100-character code.
    ///
    /// The code is mixed case like a real token (`GW1-AbCdEf-...`). A run of capitals alone
    /// would let the encoder switch to its denser alphanumeric mode, a smaller code than any
    /// real link gets.
    fn sample_link() -> String {
        let mut link = String::from(
            "pleochroma://pair?v=1&r=viewer&n=Studio+PC&a=192.168.178.20:7878&a=10.0.0.5:7878&a=172.16.1.9:7878&e=7879&t=GW1-",
        );
        for c in "aB3x".chars().cycle() {
            if link.len() >= 217 {
                break;
            }
            link.push(c);
        }
        link
    }

    /// The modules of the code for `text`: how many per side, and which are dark.
    fn modules_of(text: &str) -> (usize, Vec<bool>) {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).expect("fits");
        let dark = code.to_colors().iter().map(|c| *c == Color::Dark).collect();
        (code.width(), dark)
    }

    /// The gray of the pixel at (`x`, `y`).
    fn gray(bitmap: &QrBitmap, x: usize, y: usize) -> u8 {
        bitmap.rgba[(y * bitmap.side as usize + x) * 4]
    }

    #[test]
    fn a_link_of_217_characters_is_version_11() {
        let link = sample_link();
        assert_eq!(link.len(), 217);
        assert_eq!(modules_of(&link).0, 61);
    }

    /// The picture has the displayed size for a link of any length, not a size that
    /// is a whole number of pixels per module for one length only.
    #[test]
    fn every_link_length_gives_a_picture_of_one_size() {
        for length in [1_usize, 40, 120, 217, 330, 480] {
            let link = format!("pleochroma://pair?t={}", "aB3x".repeat(length).as_str());
            let bitmap = render(&link).expect("fits");
            assert_eq!(bitmap.side as usize, TARGET_PIXELS, "{length}");
            assert_eq!(
                bitmap.rgba.len(),
                TARGET_PIXELS * TARGET_PIXELS * 4,
                "{length}"
            );
        }
    }

    /// A module is as wide as the next. The dark area of the picture is the area of the
    /// dark modules (which an uneven module width would not give), at any link length.
    #[test]
    fn modules_have_equal_width_whatever_the_link_length() {
        for length in [10_usize, 60, 100] {
            let link = format!("pleochroma://pair?t={}", "aB3x".repeat(length).as_str());
            let bitmap = render(&link).expect("fits");
            let (modules, dark) = modules_of(&link);
            let total = modules + 2 * QUIET_MODULES;
            let as_f64 = |n: usize| f64::from(u32::try_from(n).expect("a small number"));
            let expected = as_f64(dark.iter().filter(|d| **d).count())
                * (as_f64(TARGET_PIXELS) / as_f64(total)).powi(2);
            let shown: f64 = bitmap
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| f64::from(255 - pixel[0]) / 255.0)
                .sum();
            assert!(
                (shown - expected).abs() < expected * 0.005,
                "{length}: {shown} against {expected}"
            );
        }
        // The dialog scales the picture smoothly, so the gray edges keep the widths equal at
        // the size of the wide and of the compact layout.
        let dialog = include_str!("../../ui/pair_dialog.slint");
        assert!(
            dialog.contains("image-rendering: smooth;")
                && !dialog.contains("image-rendering: pixelated"),
            "the pairing dialog does not scale its code smoothly"
        );
    }

    #[test]
    fn the_quiet_zone_is_white_and_the_first_finder_module_is_black() {
        let bitmap = render(&sample_link()).expect("fits");
        let side = bitmap.side as usize;
        let (modules, _) = modules_of(&sample_link());
        let total = modules + 2 * QUIET_MODULES;
        // Pixels wholly inside the four-module quiet zone (a little short of its edge).
        let quiet = QUIET_MODULES * side / total - 1;
        for y in 0..side {
            for x in 0..side {
                if x < quiet || y < quiet || x >= side - quiet || y >= side - quiet {
                    assert_eq!(
                        &bitmap.rgba[(y * side + x) * 4..][..4],
                        &[255, 255, 255, 255]
                    );
                }
            }
        }
        // The middle of the first module of the top-left finder pattern is dark.
        let middle = (QUIET_MODULES * side + side / 2) / total;
        assert_eq!(gray(&bitmap, middle, middle), 0);
    }

    #[test]
    fn only_opaque_grays_are_used() {
        let bitmap = render("pleochroma://pair?v=1").expect("fits");
        for pixel in bitmap.rgba.as_chunks::<4>().0 {
            assert!(pixel[0] == pixel[1] && pixel[1] == pixel[2] && pixel[3] == 255);
        }
    }

    #[test]
    fn text_past_the_largest_code_gives_none() {
        let too_long = "A".repeat(8000);
        assert!(render(&too_long).is_none());
    }
}
