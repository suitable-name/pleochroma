//! The two passes of one optical diagnostics job and how a pass is cut into row tiles.

use pleochroma::{
    cast::f32_to_u32,
    color::metrics::{MAX_DIAGNOSTIC_PIXELS, OpticalImage, OpticalImageError, OpticalPixel},
};

/// The two passes of one job: a small single-sample draft, then the refinement.
///
/// Each entry is `(edge pixels of the longer side, samples per pixel, refined)`.
pub const PASSES: [(u32, u32, bool); 2] = [(128, 1, false), (320, 4, true)];

/// Size of a pass: the longer edge becomes `edge` pixels, never larger than the frame.
#[must_use]
pub fn pass_extent(frame: u32, edge: u32, longest: u32) -> u32 {
    let scale = (edge as f32 / longest.max(1) as f32).min(1.0);
    f32_to_u32((frame as f32 * scale).round().max(1.0))
}

/// The row bands of a frame of `height` rows cut into `tiles` contiguous tiles.
///
/// Returns `(first_row, rows)` pairs, top row first, covering all `height` rows without a
/// gap or an overlap. Every band has at least one row: the first `height % tiles` bands get
/// one row more than the rest, and when there are more tiles than rows the trailing empty
/// bands are left out. A zero `tiles` counts as one, and an empty frame has no bands.
#[must_use]
pub fn tile_rows(height: u32, tiles: u32) -> Vec<(u32, u32)> {
    let bands = tiles.max(1);
    let base = height / bands;
    let extra = height % bands;
    let mut out = Vec::new();
    let mut first = 0;
    for index in 0..bands {
        let rows = base + u32::from(index < extra);
        if rows > 0 {
            out.push((first, rows));
            first += rows;
        }
    }
    out
}

/// Merges the tiles of one pass, evaluated in row bands with `tile_origin`, into the single
/// image the serial pass gives.
///
/// `width` and `height` are the pass's own extent and `samples` its samples per pixel. The
/// tiles must be full-width, non-overlapping bands whose rows cover `height`, each with
/// `width * rows` pixels and the same `samples`, `fire_computed` and `scint_computed` flags.
/// The merged image has its energies computed only when every tile does.
/// Pixels are placed by `origin[1]`. The total is summed over the merged pixels in row-major
/// order, as `evaluate_optical_image` sums it; the merged image's origin is `[0, 0]`.
///
/// # Errors
///
/// [`OpticalImageError::ResourceLimit`] for an empty or oversized pass or zero samples;
/// [`OpticalImageError::InvalidInput`] for tiles that do not form the frame.
pub fn merge_tiles(
    width: u32,
    height: u32,
    samples: u32,
    tiles: Vec<OpticalImage>,
) -> Result<OpticalImage, OpticalImageError> {
    let width_usize = usize::try_from(width).map_err(|_| OpticalImageError::InvalidInput)?;
    let height_usize = usize::try_from(height).map_err(|_| OpticalImageError::InvalidInput)?;
    let count = width_usize
        .checked_mul(height_usize)
        .ok_or(OpticalImageError::ResourceLimit)?;
    if count == 0 || count > MAX_DIAGNOSTIC_PIXELS || samples == 0 || samples > 64 {
        return Err(OpticalImageError::ResourceLimit);
    }
    let mut ordered = tiles;
    let Some(first) = ordered.first() else {
        return Err(OpticalImageError::InvalidInput);
    };
    let fire_computed = first.fire_computed;
    let scint_computed = first.scint_computed;
    let energy_computed = ordered.iter().all(|tile| tile.energy_computed);
    ordered.sort_by_key(|tile| tile.origin[1]);
    let mut pixels = vec![OpticalPixel::default(); count];
    let mut covered = 0_u32;
    let mut at = 0_usize;
    for tile in &ordered {
        if tile.width != width
            || tile.height == 0
            || tile.samples != samples
            || tile.fire_computed != fire_computed
            || tile.scint_computed != scint_computed
            || tile.origin[0] != 0
            || tile.origin[1] != covered
        {
            return Err(OpticalImageError::InvalidInput);
        }
        let end = covered
            .checked_add(tile.height)
            .filter(|&end| end <= height)
            .ok_or(OpticalImageError::InvalidInput)?;
        let rows = usize::try_from(tile.height).map_err(|_| OpticalImageError::InvalidInput)?;
        let len = width_usize
            .checked_mul(rows)
            .ok_or(OpticalImageError::InvalidInput)?;
        if tile.pixels.len() != len {
            return Err(OpticalImageError::InvalidInput);
        }
        let target = pixels
            .get_mut(at..at + len)
            .ok_or(OpticalImageError::InvalidInput)?;
        target.copy_from_slice(&tile.pixels);
        at += len;
        covered = end;
    }
    if covered != height {
        return Err(OpticalImageError::InvalidInput);
    }
    let mut total = OpticalPixel::default();
    for pixel in &pixels {
        total.hits += pixel.hits;
        for (sum, n) in total.classes.iter_mut().zip(pixel.classes) {
            *sum += n;
        }
        total.fire_sum_deg += pixel.fire_sum_deg;
        total.fire_qualified += pixel.fire_qualified;
        total.fire_rejected += pixel.fire_rejected;
        total.energy_brilliance += pixel.energy_brilliance;
        total.energy_glare += pixel.energy_glare;
    }
    Ok(OpticalImage {
        width,
        height,
        samples,
        fire_computed,
        scint_computed,
        energy_computed,
        origin: [0, 0],
        pixels,
        total,
    })
}
