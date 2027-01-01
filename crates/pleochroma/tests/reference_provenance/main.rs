//! Audits the recorded calibrations and, in the full research checkout, the retained raw spectra.
//!
//! A reduced checkout lists every check it cannot run as an ignored test (see `availability`).

/// A listed test for each check whose owner-only input this checkout omits. It is ignored with
/// that reason, and running it anyway fails, so it never counts as passed.
#[cfg(pleochroma_reduced_spectral_fixtures)]
macro_rules! pending_checks {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        #[ignore = "pending: needs the owner-only raw spectra, which this checkout omits"]
        fn $name() {
            panic!("{} cannot be proven in a reduced checkout", stringify!($name));
        }
    )*};
}

mod availability;
mod calibration;
mod inventory;
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
mod observations;
#[cfg(pleochroma_reduced_spectral_fixtures)]
mod observations {
    pending_checks!(
        test_d02_andalusite_gamma_alias_is_quarantined,
        test_d03_counts_distinguish_full_and_inclusive_retained_axes,
        test_d04_ruby_transmittance_and_aligned_zircon_differences,
        test_d05_zoisite_discontinuities_are_preserved_and_localized,
        test_d06_signed_reference_is_kept_unclamped_and_unfitted,
    );
}
mod table;
