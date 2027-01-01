//! The pure sizes and styles of a compare frame: the traced image size, the physical pixel
//! size of an image slot, the placeholder hatch and the solid raster's style.

use pleochroma_solid::raster::SolidStyle;

/// The traced image's longest edge, in pixels -- see [`traced_size`].
pub const TRACED_MAX_EDGE: u32 = 384;

/// A solid image's longest allowed edge in pixels -- a guard against a huge
/// high-DPI window allocating an absurd raster, far above any real window.
const MAX_SOLID_EDGE: u32 = 4096;

/// The solid raster's opaque background, `Theme.bg-input` (`#12141c`) in the normal
/// palette. Opaque on purpose: the split view overlays the two images, and a
/// transparent background would let the other side show through around the stone.
///
/// It stays this color in high contrast, where `Theme.bg-input` is black: the color
/// is baked into the pixels on a worker thread, so a theme switch would not repaint the
/// frames already delivered, and the picture is content (like the Design
/// viewport's own backdrop). The frame the picture sits in follows the theme.
const SOLID_BACKGROUND: [u8; 4] = [0x12, 0x14, 0x1c, 0xff];

/// The placeholder hatch's two colors and stripe period (pixels), for a side with
/// nothing honest to draw.
const PLACEHOLDER_DARK: [u8; 4] = SOLID_BACKGROUND;
const PLACEHOLDER_LIGHT: [u8; 4] = [0x25, 0x2b, 0x3b, 0xff];
const PLACEHOLDER_PERIOD: u32 = 10;

/// The flat grey solid style of a comparison frame.
///
/// The Design picture's Solid view defaults (Lambert + rim on a light grey base, preform
/// planes tinted) on an opaque background, with no selection/hover overlays -- a comparison
/// has no selection of its own.
///
/// With `high_contrast` (the app's theme) the palette is [`SolidStyle::high_contrast`]
/// instead: light edges and a darker face fill. The comparison is a live viewport, so it
/// follows the theme; the catalogue thumbnails, variants, history, rough plan and pose
/// preview keep the default style on purpose.
#[must_use]
pub fn solid_style(preform_planes: usize, high_contrast: bool) -> SolidStyle {
    SolidStyle {
        background: SOLID_BACKGROUND,
        // The leading `preform_planes` facets are the rough's own; the stone is built with the
        // same count, so a cut in a preform wall is a cut facet, not tinted.
        preform_facets: SolidStyle::leading_preform_flags(preform_planes),
        ..if high_contrast {
            SolidStyle::high_contrast()
        } else {
            SolidStyle::viewport()
        }
    }
}

/// The traced frame size for a `size` image slot.
///
/// Unchanged up to [`TRACED_MAX_EDGE`] on the longest edge, else scaled down to it keeping
/// the aspect ratio -- the camera's field of view is vertical and its horizontal extent
/// follows the aspect, so a proportional scale frames the stone exactly as the solid frame
/// of the full slot does.
#[must_use]
pub fn traced_size(size: (u32, u32)) -> (u32, u32) {
    let (width, height) = (size.0.max(1), size.1.max(1));
    let longest = width.max(height);
    if longest <= TRACED_MAX_EDGE {
        return (width, height);
    }
    let scale = f64::from(TRACED_MAX_EDGE) / f64::from(longest);
    let scaled = |edge: u32| pleochroma::cast::f64_to_u32((f64::from(edge) * scale).round()).max(1);
    (scaled(width), scaled(height))
}

/// A logical image-slot size in physical pixels at `scale_factor`, each edge clamped to
/// `[0, 4096]`.
#[must_use]
pub fn pixel_size(width: f32, height: f32, scale_factor: f32) -> (u32, u32) {
    let edge = |logical: f32| {
        let physical = (logical * scale_factor).round();
        if physical.is_finite() && physical > 0.0 {
            pleochroma::cast::f32_to_u32(physical).min(MAX_SOLID_EDGE)
        } else {
            0
        }
    };
    (edge(width), edge(height))
}

/// A diagonal-hatch placeholder for a side with nothing honest to draw (it does
/// not solve, or -- traced -- its material does not resolve). The status line says
/// which and why.
#[must_use]
pub fn placeholder_rgba(size: (u32, u32)) -> Vec<u8> {
    let (width, height) = (size.0.max(1), size.1.max(1));
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            let stripe = ((x + y) / PLACEHOLDER_PERIOD).is_multiple_of(2);
            rgba.extend_from_slice(if stripe {
                &PLACEHOLDER_LIGHT
            } else {
                &PLACEHOLDER_DARK
            });
        }
    }
    rgba
}
