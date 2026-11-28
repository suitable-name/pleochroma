//! Linear images from coded samples: 8-bit sRGB and 16-bit values, and the ICC tone-curve
//! test that tells linear from encoded 16-bit data.
//!
//! These need neither the `image` nor the `rawler` crate and are always built; the file
//! decoders that call them live in `decode` behind the `photo-decode` feature.

use super::{
    linear::{LinearImage, PhotometryError, SourceKind},
    srgb::{srgb_to_linear, srgb8_table},
};

/// The number of samples of an interleaved RGB image, `None` when the size overflows.
fn rgb_sample_count(width: usize, height: usize) -> Option<usize> {
    width.checked_mul(height)?.checked_mul(3)
}

/// The size error of a sample list that does not match its image size.
fn sample_count_error(samples: usize, width: usize, height: usize) -> PhotometryError {
    PhotometryError::Invalid(format!(
        "{samples} samples for a {width}x{height} RGB image"
    ))
}

/// A [`LinearImage`] from interleaved 8-bit sRGB samples.
///
/// # Errors
///
/// [`PhotometryError::Invalid`] when the sample count does not match the size.
pub fn from_srgb8(
    width: usize,
    height: usize,
    samples: &[u8],
) -> Result<LinearImage, PhotometryError> {
    if rgb_sample_count(width, height) != Some(samples.len()) {
        return Err(sample_count_error(samples.len(), width, height));
    }
    let table = srgb8_table();
    let pixels = samples
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| {
            [
                table[usize::from(c[0])],
                table[usize::from(c[1])],
                table[usize::from(c[2])],
            ]
        })
        .collect();
    LinearImage::from_pixels(width, height, pixels, SourceKind::Rgb8)
}

/// A [`LinearImage`] from interleaved 16-bit samples. `linear` says the values already are
/// linear light; otherwise they are sRGB-encoded and the image is flagged non-linear.
///
/// # Errors
///
/// [`PhotometryError::Invalid`] when the sample count does not match the size.
pub fn from_rgb16(
    width: usize,
    height: usize,
    samples: &[u16],
    linear: bool,
) -> Result<LinearImage, PhotometryError> {
    if rgb_sample_count(width, height) != Some(samples.len()) {
        return Err(sample_count_error(samples.len(), width, height));
    }
    let decode = |code: u16| {
        let unit = f32::from(code) / 65535.0;
        if linear { unit } else { srgb_to_linear(unit) }
    };
    let pixels = samples
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| [decode(c[0]), decode(c[1]), decode(c[2])])
        .collect();
    let mut image = LinearImage::from_pixels(width, height, pixels, SourceKind::Tiff16)?;
    image.non_linear_source = !linear;
    Ok(image)
}

/// The big-endian `u32` at `base + offset`, `None` outside the profile or on overflow.
fn be32(profile: &[u8], base: usize, offset: usize) -> Option<u32> {
    let at = base.checked_add(offset)?;
    let bytes: [u8; 4] = profile.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

/// The big-endian `u16` at `base + offset`, `None` outside the profile or on overflow.
fn be16(profile: &[u8], base: usize, offset: usize) -> Option<u16> {
    let at = base.checked_add(offset)?;
    let bytes: [u8; 2] = profile.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

/// Whether the `curv` tone curve at `at` is the identity: no entries, a gamma of 1.0 (the
/// `u8Fixed8` 256), or a table whose entries lie on the line from 0 to 65535.
fn curve_is_linear(profile: &[u8], at: usize) -> bool {
    match be32(profile, at, 8) {
        Some(0) => true,
        Some(1) => be16(profile, at, 12) == Some(256),
        Some(count) => {
            let last = u64::from(count) - 1;
            (0..u64::from(count)).all(|i| {
                let Some(entry) = usize::try_from(i)
                    .ok()
                    .and_then(|i| i.checked_mul(2))
                    .and_then(|i| i.checked_add(12))
                    .and_then(|i| be16(profile, at, i))
                else {
                    return false;
                };
                // The identity's entry is `i / last * 65535`; one code of slack.
                let want = i * 65535 / last;
                u64::from(entry).abs_diff(want) <= 1
            })
        }
        None => false,
    }
}

/// Whether the parametric curve `para` at `at` is `Y = X^g` with a gamma of 1.0.
fn parametric_is_linear(profile: &[u8], at: usize) -> bool {
    // Function type 0 is `Y = X^g` with g an s15Fixed16.
    let function = be16(profile, at, 8);
    let gamma = be32(profile, at, 12).map(|raw| f64::from(raw.cast_signed()) / 65536.0);
    function == Some(0) && gamma.is_some_and(|g| (g - 1.0).abs() < 1e-3)
}

/// The verdict of the first red (or grey) tone-curve tag of the profile; `None` when there is
/// none or the table cannot be read.
fn tone_curve_is_linear(profile: &[u8]) -> Option<bool> {
    let tags = be32(profile, 128, 0)?;
    for i in 0..usize::try_from(tags).unwrap_or(usize::MAX).min(256) {
        let entry = 132 + 12 * i;
        let sig = be32(profile, entry, 0)?;
        let offset = usize::try_from(be32(profile, entry, 4)?).ok()?;
        if sig != u32::from_be_bytes(*b"rTRC") && sig != u32::from_be_bytes(*b"kTRC") {
            continue;
        }
        let kind = be32(profile, offset, 0)?;
        if kind == u32::from_be_bytes(*b"curv") {
            return Some(curve_is_linear(profile, offset));
        }
        if kind == u32::from_be_bytes(*b"para") {
            return Some(parametric_is_linear(profile, offset));
        }
        return None;
    }
    None
}

/// Whether a profile's text says "linear" and not "non-linear" or "nonlinear".
fn text_says_linear(profile: &[u8]) -> bool {
    let lowered: Vec<u8> = profile.iter().map(u8::to_ascii_lowercase).collect();
    lowered.windows(6).enumerate().any(|(at, window)| {
        let before = &lowered[..at];
        window == b"linear"
            && !before.ends_with(b"non")
            && !before.ends_with(b"non-")
            && !before.ends_with(b"non ")
    })
}

/// Whether an ICC profile describes linear light.
///
/// That holds when its tone curve (`rTRC`, or `kTRC` for a grey
/// profile) is the identity or a gamma of 1.0, or, when it has no readable tone curve, its text
/// says "linear" (and not "non-linear").
#[must_use]
pub fn icc_is_linear(profile: &[u8]) -> bool {
    tone_curve_is_linear(profile).unwrap_or_else(|| text_says_linear(profile))
}

/// Whether an ICC profile names itself an sRGB profile (its text holds "sRGB").
///
/// A profile that
/// does not (Adobe RGB, Display P3, a camera profile) describes other primaries or another curve
/// than the sRGB decoding of this module assumes.
#[must_use]
pub fn icc_names_srgb(profile: &[u8]) -> bool {
    profile
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"srgb"))
}
