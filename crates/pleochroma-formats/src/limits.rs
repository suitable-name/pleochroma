//! The magnitude bound that every format of this crate applies to a number of a design.

/// The largest magnitude a number of a design may have in any format of this crate (`.asc`,
/// `.gcs` and `.psdd`, read and write). Real designs are normalised to `max(|x|,|y|) = 1`
/// with angles up to 180, so a bound of a million is generous, and it keeps every product
/// and sum the readers and the converter form (`n·v` sums, `angle * teeth`) finite.
pub const MAX_MAGNITUDE: f64 = 1e6;

/// The most facet planes a written solid may have, every index of every tier counted.
///
/// Solving the facet polygons clips each plane against all others, so the work grows with the
/// square of the count. The bound is the largest scene the renderer and the render protocol
/// carry (`pleochroma-net`, `scene::MAX_PLANES`), so no design the program can draw exceeds it.
pub const MAX_WRITTEN_FACETS: usize = 4096;

/// Whether `value` is finite and within [`MAX_MAGNITUDE`] in magnitude.
pub const fn in_range(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_MAGNITUDE
}

#[cfg(test)]
mod tests;
