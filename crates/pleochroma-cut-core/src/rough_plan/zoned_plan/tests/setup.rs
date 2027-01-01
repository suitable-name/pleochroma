//! How a fit was made, stored with its report.

use super::*;
use crate::rough_plan::colour_fit::solve::{FitSetupRecord, FitSurface};

/// A record of how a fit was made, with the given skin.
fn setup_record(surface: FitSurface) -> FitSetupRecord {
    FitSetupRecord {
        rough_name: "Tourmaline 1".to_owned(),
        rig_name: "Eight views".to_owned(),
        view_names: vec!["A".to_owned(), "B".to_owned()],
        mask_notes: vec!["A: 12 % of the pixels are masked".to_owned()],
        surface,
        panel_setback_mm: 30.0,
        panel_size_mm: 80.0,
        edge_band_px: 4,
        coverage_notes: vec!["A spectrum covers part of the range.".to_owned()],
    }
}

/// How a fit was made goes with it through the stored text, older texts still read, and a
/// record with a number that is not finite is refused.
#[test]
fn a_stored_fit_keeps_how_it_was_made() {
    for surface in [
        FitSurface::Polished,
        FitSurface::Frosted { alpha: 0.25 },
        FitSurface::FrostedSearched,
    ] {
        let mut fit = minimal_fit(2);
        fit.setup = Some(setup_record(surface));
        let text = encode_fit(&fit).expect("a valid report");
        let read = decode_fit(&text).expect("the report reads back");
        assert_eq!(read.setup, fit.setup, "{surface:?}");
        assert_eq!(read.without_residual_maps().setup, fit.setup, "{surface:?}");
    }

    let bare = encode_fit(&minimal_fit(2)).expect("a valid report");
    assert!(!bare.contains("\"setup\""), "{bare}");
    assert!(bare.contains(&format!("\"version\":{FIT_VERSION}")), "{bare}");
    assert_eq!(decode_fit(&bare).expect("an older report").setup, None);

    let mut old = minimal_fit(2);
    old.version = 1;
    old.setup = Some(setup_record(FitSurface::Polished));
    let upgraded = old.clone().upgraded();
    assert_eq!(upgraded.version, FIT_VERSION);
    assert_eq!(upgraded.setup, old.setup);

    for spoil in [
        |setup: &mut FitSetupRecord| setup.panel_size_mm = f64::NAN,
        |setup: &mut FitSetupRecord| {
            setup.surface = FitSurface::Frosted {
                alpha: f32::INFINITY,
            };
        },
        |setup: &mut FitSetupRecord| setup.panel_setback_mm = f64::NEG_INFINITY,
    ] {
        let mut setup = setup_record(FitSurface::Polished);
        spoil(&mut setup);
        let mut fit = minimal_fit(2);
        fit.setup = Some(setup);
        assert_eq!(
            fit.validate(),
            Err("a number of the fit's setup is not finite".to_owned())
        );
    }
}
