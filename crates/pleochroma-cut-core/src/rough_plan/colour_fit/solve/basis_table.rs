//! The fit basis tabulated at whole nanometers.
//!
//! The body-color integral samples the absorption at every whole nanometer from 380 to 780, and
//! every sample of the smooth basis needs the values of all fourteen Gaussians there. They depend
//! on the wavelength only, so they are computed once, by the very formula the direct evaluation
//! uses ([`basis_value`]), and read from the table afterwards: the values are bit for bit the same.

use std::sync::OnceLock;

use super::models::{FIT_BASIS_NM, basis_value};

/// The first tabulated wavelength, nm.
const FIRST_NM: u16 = 380;
/// The last tabulated wavelength, nm.
const LAST_NM: u16 = 780;
/// The bands of the fit basis.
const BANDS: usize = FIT_BASIS_NM.len();

static TABLE: OnceLock<Vec<[f64; BANDS]>> = OnceLock::new();

fn table() -> &'static [[f64; BANDS]] {
    TABLE.get_or_init(|| {
        (FIRST_NM..=LAST_NM)
            .map(|nm| {
                let lambda = f64::from(nm);
                std::array::from_fn(|k| basis_value(&FIT_BASIS_NM, k, lambda))
            })
            .collect()
    })
}

/// The values of all bands at `lambda_nm`, when it is a whole number of nanometers in the table
/// (380 to 780); `None` for any other wavelength.
pub(super) fn basis_row(lambda_nm: f64) -> Option<&'static [f64; BANDS]> {
    let offset = lambda_nm - f64::from(FIRST_NM);
    if !(0.0..=f64::from(LAST_NM - FIRST_NM)).contains(&offset) || offset.fract() != 0.0 {
        return None;
    }
    table().get(pleochroma::cast::f64_to_usize(offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 14 basis Gaussians are tabulated once, not recomputed per call, and every table
    /// entry is the formula's value to the bit (the table is 401 rows of 14, so the check is
    /// instant).
    #[test]
    fn the_table_holds_exactly_the_value_of_the_formula() {
        // One table behind every call: the same row is handed out each time, not rebuilt.
        let first = basis_row(450.0).expect("tabulated");
        let second = basis_row(450.0).expect("tabulated");
        assert!(std::ptr::eq(first, second));
        for nm in FIRST_NM..=LAST_NM {
            let lambda = f64::from(nm);
            let row = basis_row(lambda).expect("a whole nanometer in range is tabulated");
            for (k, value) in row.iter().enumerate() {
                assert_eq!(
                    value.to_bits(),
                    basis_value(&FIT_BASIS_NM, k, lambda).to_bits(),
                    "band {k} at {nm} nm"
                );
            }
        }
    }

    /// Other wavelengths are not tabulated: a fraction, a value outside the range, a NaN.
    #[test]
    fn other_wavelengths_are_not_tabulated() {
        for lambda in [
            379.0,
            780.5,
            781.0,
            500.25,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert!(basis_row(lambda).is_none(), "{lambda} nm");
        }
    }

    /// The model's `basis` gives the same bits through the table as the formula does.
    #[test]
    fn the_model_reads_the_same_bits_through_the_table() {
        for lambda in [380.0, 450.0, 540.0, 780.0, 450.5] {
            for k in 0..FIT_BASIS_NM.len() {
                assert_eq!(
                    super::super::SmoothBasisModel::basis(k, lambda).to_bits(),
                    basis_value(&FIT_BASIS_NM, k, lambda).to_bits(),
                    "band {k} at {lambda} nm"
                );
            }
        }
    }
}
