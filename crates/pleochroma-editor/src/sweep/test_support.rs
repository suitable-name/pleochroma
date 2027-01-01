//! Helpers shared by the sweep and Trials tests: the standard round brilliant template and
//! its tier positions, the range and options builders, the built-in diamond and the common
//! test figures.

use super::{RowMetrics, SweepOptions, SweepRange};
use crate::{
    EditorSession,
    material_lookup::{StoneMaterial, resolve_stone_material},
};
use pleochroma::color::metrics::AsetAreaShares;
use pleochroma_cut_core::{
    BuiltinMaterials, ConstraintTier, Design, History, MaterialSelection, PreformSpec, ScheduleMeta,
};

/// Positions in the standard round brilliant template.
pub const TABLE: usize = 0;
pub const CROWN_MAIN: usize = 2;
pub const UPPER_GIRDLE: usize = 3;
pub const GIRDLE: usize = 4;
pub const PAVILION_MAIN: usize = 5;
pub const LOWER_GIRDLE: usize = 6;
pub const CULET: usize = 7;

/// The template: eight pinned tiers that solve and close (Pavilion Main at -41).
pub fn rbc() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    design
}

/// An editor session over `design` with an empty history.
pub fn session_of(design: Design) -> EditorSession {
    EditorSession::with_history(design, History::new())
}

/// A sweep range from `from_deg` to `to_deg` in steps of `step_deg`, in magnitudes.
pub fn range(from_deg: f64, to_deg: f64, step_deg: f64) -> SweepRange {
    SweepRange {
        from_deg,
        to_deg,
        step_deg,
    }
}

/// Sweep options with `workers` workers and whether to average the tilt.
pub fn options(workers: usize, tilt_average: bool) -> SweepOptions {
    SweepOptions {
        tilt_average,
        workers,
    }
}

/// Whether `a` and `b` are equal to within a billionth.
pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The built-in diamond, for scoring tests.
pub fn diamond() -> StoneMaterial {
    let selection = MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::none()
    };
    resolve_stone_material(&selection, 2.42, &BuiltinMaterials).expect("built-in diamond")
}

/// Figures with the given table-up brilliance and windowing and fixed other figures.
pub fn figures(brilliance: f32, windowing: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct: brilliance,
        windowing_pct: windowing,
        extinction_pct: 10.0,
        fire_index: 20.0,
        scintillation_pct: 30.0,
        yield_pct: Some(40.0),
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: None,
        aset: None,
    }
}

/// The figures of [`figures`], with Zones (ASET-style) shares and a Contrast of `contrast`.
pub fn figures_with_aset(brilliance: f32, windowing: f32, contrast: f32) -> RowMetrics {
    RowMetrics {
        aset: Some(AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast,
        }),
        ..figures(brilliance, windowing)
    }
}
