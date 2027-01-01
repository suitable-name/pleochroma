//! The rows of the `cie_tables` uniform buffer of the transport shaders.
//!
//! 81 observer rows `[x_bar, y_bar, z_bar, 0]`, then 41 visible and nine UV D65 rows
//! `[power, 0, 0, 0]`. This is the `CieTables` layout that `build/cie_tables.rs` declares.
//! Both sides interpolate values from the same Rust tables. Building the rows needs no device, so the
//! shader validation tests of every feature set read them; `renderer::gpu::cie_tables` uploads
//! them.

use crate::{
    color::cie1931::CIE_1931_TABLE,
    optics::raytracer::environment::{CIE_D65_SPD_300_380_10NM, CIE_D65_SPD_380_780_10NM},
};

/// The rows of the `cie_tables` buffer: the observer rows, then the D65 rows.
#[must_use]
pub fn cie_table_rows() -> Vec<[f32; 4]> {
    let observer = CIE_1931_TABLE.iter().map(|&[x, y, z]| [x, y, z, 0.0]);
    let daylight = CIE_D65_SPD_380_780_10NM
        .iter()
        .chain(&CIE_D65_SPD_300_380_10NM)
        .map(|&power| [power, 0.0, 0.0, 0.0]);
    observer.chain(daylight).collect()
}
