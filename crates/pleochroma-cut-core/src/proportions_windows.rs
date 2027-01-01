//! Proportion-window verdicts for a solved design.
//!
//! Verdicts ("within" / "near" / "outside") for a solved design's proportion
//! readouts (table %, crown angle, pavilion angle, total depth %, girdle
//! thickness %) against published/rule-of-thumb reference windows, keyed by
//! shape class and material band in the tables below. [`crate::yield_metrics::proportions`]
//! ([`pleochroma::geometry::stone_metrics::StoneProportions`]) already reports
//! the raw numbers; this module only judges them.
//!
//! # Scope and honesty
//!
//! Only [`ShapeClass::Round`] carries shape-specific windows: the round brilliant
//! is the only shape with verified, closing templates (see [`crate::templates`]).
//! Every other [`ShapeClass`] falls back to the same generic "widely published
//! lapidary rule of thumb" windows that [`MaterialClass::Mid`] (and [`MaterialClass::Low`],
//! except for the pavilion angle, which needs a higher window) use for Round. This crate has no cushion, oval, step or trillion reference data,
//! so those shapes must not be presented as if it did. See each table entry's
//! `source` field for its citation.
//!
//! Windows are one-sided or two-sided ranges with a "near" margin: a value
//! inside `[min, max]` is [`Verdict::Within`]; a value within `near_margin` of
//! either bound (but outside it) is [`Verdict::Near`]; anything further is
//! [`Verdict::Outside`]. [`classify`] implements exactly that.

use crate::optics_hints::{SAFE_MARGIN_DEG, critical_angle_deg};

/// The faceting style a design's schedule was authored for -- decides which
/// reference window row [`table_percent_window`] and friends look up.
///
/// Classifying a real [`crate::design::Design`] into one of these is an
/// app-layer job (symmetry order, mirror flag, and eventually facet-shape
/// heuristics), not this module's: this module only judges an already-decided
/// class against a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeClass {
    /// Radially symmetric, 6-fold or higher, mirrored: the round brilliant family.
    Round,
    /// A rounded, elongated outline with no dedicated reference data here --
    /// judged against the same generic lapidary windows as
    /// [`Self::StepEmerald`]/[`Self::Trillion`]/[`Self::Other`].
    CushionOval,
    /// Rectangular step facets (an emerald cut's ladder) -- no dedicated
    /// reference data here; see this module's own top doc comment.
    StepEmerald,
    /// 3-fold symmetry -- no dedicated reference data here; see this module's
    /// own top doc comment.
    Trillion,
    /// Anything this app cannot confidently classify -- the honest default,
    /// judged against the same generic lapidary windows as the three shapes
    /// above.
    Other,
}

/// The material band a design's effective refractive index falls into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialClass {
    /// `n_d < 1.6` -- quartz and similar low-index colored stones.
    Low,
    /// `1.6 <= n_d < 1.8` -- most colored gemstones (sapphire, spinel,
    /// tourmaline).
    Mid,
    /// `n_d >= 1.8` -- diamond, zircon, cubic zirconia, synthetic moissanite.
    High,
}

impl MaterialClass {
    /// Classifies `n_d` into a [`MaterialClass`] band. The two boundaries
    /// (1.6, 1.8) match the `Low`/`Mid`/`High` cutoffs documented on
    /// [`MaterialClass`]'s own variants. A non-finite `n_d` has no band of its own
    /// and reads as `Mid`, the generic lapidary band, rather than as `High` (which
    /// is what two failed comparisons would otherwise give for `NaN`).
    #[must_use]
    pub const fn from_ri(n_d: f64) -> Self {
        if !n_d.is_finite() {
            Self::Mid
        } else if n_d < 1.6 {
            Self::Low
        } else if n_d < 1.8 {
            Self::Mid
        } else {
            Self::High
        }
    }
}

/// A judged value's relationship to its reference [`ProportionWindow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Inside `[min, max]`.
    Within,
    /// Outside `[min, max]` but within `near_margin` of the nearer bound.
    Near,
    /// Further than `near_margin` past either bound.
    Outside,
}

/// One reference window: an inclusive `[min, max]` range, a "near" margin on
/// either side, a one-line reason shown alongside the verdict chip, and the
/// citation for where the range comes from.
#[derive(Debug, Clone, Copy)]
pub struct ProportionWindow {
    /// The reference range's lower bound.
    pub min: f64,
    /// The reference range's upper bound.
    pub max: f64,
    /// How far past `min`/`max` still reads as [`Verdict::Near`] rather than
    /// [`Verdict::Outside`].
    pub near_margin: f64,
    /// A one-line reason shown next to the verdict chip.
    pub reason: &'static str,
    /// Where this window's numbers come from, for the doc-comment citation
    /// and (eventually) a tooltip.
    pub source: &'static str,
}

/// Classifies `value` against `window` -- see this module's own top doc
/// comment for the three-band rule.
#[must_use]
pub fn classify(value: f64, window: &ProportionWindow) -> Verdict {
    if value >= window.min && value <= window.max {
        Verdict::Within
    } else if value >= window.min - window.near_margin && value <= window.max + window.near_margin {
        Verdict::Near
    } else {
        Verdict::Outside
    }
}

/// One metric this module carries a reference window for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    /// Table diameter as a percentage of the stone's own width.
    TablePercent,
    /// Crown angle from the girdle plane, in degrees.
    CrownAngle,
    /// Pavilion angle from the girdle plane, in degrees.
    PavilionAngle,
    /// Total depth as a percentage of the stone's own width.
    TotalDepthPercent,
    /// Girdle thickness as a percentage of the stone's own width.
    GirdleThicknessPercent,
}

/// One row of the static reference table -- see [`WINDOWS`].
struct Entry {
    shape: ShapeClass,
    material: MaterialClass,
    metric: Metric,
    window: ProportionWindow,
}

/// The reference-window table: a linear `const` slice scanned by [`window_for`]. Kept
/// out of a `HashMap` so the decision path stays deterministic.
///
/// [`ShapeClass::Round`] carries material-specific rows per metric: the
/// diamond round-brilliant windows for [`MaterialClass::High`] (every index of
/// 1.8 and above, which is why the reasons name "index 1.8 and above" and not only
/// diamond); the widely published colored-stone lapidary rule of thumb (30-40
/// degrees crown) for [`MaterialClass::Mid`]; and for [`MaterialClass::Low`] the same
/// rule of thumb except the pavilion angle, which must clear the higher critical
/// angle of a low-index stone. Every other shape class reuses the SAME lapidary
/// rule-of-thumb rows regardless of material band (the `Low` pavilion row for a low
/// index) -- see this module's own top doc comment for why.
///
/// The `High` rows are a working table near the commonly quoted ideal-cut figures for a
/// round brilliant diamond, not the limits of one grading chart: the pavilion range is the
/// published GIA round-brilliant "Excellent" pavilion-angle range, and the table and crown
/// ranges are narrower than the grading ranges.
const WINDOWS: &[Entry] = &[
    // --- Round, High RI (diamond and every index of 1.8 and above): commonly quoted
    // ideal-cut round-brilliant ranges. ---
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::High,
        metric: Metric::TablePercent,
        window: ProportionWindow {
            min: 53.0,
            max: 58.0,
            near_margin: 3.0,
            reason: "Commonly quoted ideal-cut table range for a diamond round brilliant (index 1.8 and above).",
            source: "Working range near the ideal-cut table figures AGS and GIA publish for a round brilliant diamond; narrower than a grading chart's limits.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::High,
        metric: Metric::CrownAngle,
        window: ProportionWindow {
            min: 34.0,
            max: 35.0,
            near_margin: 2.0,
            reason: "Commonly quoted ideal-cut crown-angle range for a diamond round brilliant (index 1.8 and above).",
            source: "Working range near the ideal-cut crown-angle figures AGS and GIA publish for a round brilliant diamond; narrower than a grading chart's limits.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::High,
        metric: Metric::PavilionAngle,
        window: ProportionWindow {
            min: 40.6,
            max: 41.8,
            near_margin: 1.5,
            reason: "Published round-brilliant pavilion-angle range for a diamond (index 1.8 and above).",
            source: "GIA round-brilliant cut-grade pavilion-angle range for the Excellent grade (40.6 to 41.8 degrees).",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::High,
        metric: Metric::TotalDepthPercent,
        window: ProportionWindow {
            min: 59.0,
            max: 62.6,
            near_margin: 3.0,
            reason: "Commonly quoted ideal-cut total-depth range for a diamond round brilliant (index 1.8 and above).",
            source: "Working range near the ideal-cut total-depth figures AGS and GIA publish for a round brilliant diamond; not one grading chart's limits.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::High,
        metric: Metric::GirdleThicknessPercent,
        window: ProportionWindow {
            min: 1.5,
            max: 4.5,
            near_margin: 2.0,
            reason: "Thin-to-slightly-thick girdle range for a diamond round brilliant (index 1.8 and above).",
            source: "Working range for a thin-to-slightly-thick girdle, as AGS and GIA describe it for a round brilliant diamond; not one grading chart's limits.",
        },
    },
    // --- Round, Low RI (quartz, glass, opal, fluorite): the pavilion must clear the
    // critical angle of these stones (about 40 degrees for quartz, 44 for fluorite), so the
    // lapidary 40-43 degree rule of the colored stones does not apply to it. The other
    // metrics use the Mid rows. ---
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Low,
        metric: Metric::PavilionAngle,
        window: ProportionWindow {
            min: 42.5,
            max: 45.5,
            near_margin: 2.0,
            reason: "Pavilion angle above the critical angle of a low-index stone (quartz 40.4, glass 41.8, opal 43.6 degrees) plus a margin.",
            source: "Critical angle asin(1/n) plus the 2 degree safe margin of optics_hints, for the index range below 1.6; use the index-aware verdict for a specific stone.",
        },
    },
    // --- Round, Mid RI (colored stones): widely published lapidary rule
    // of thumb. ---
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Mid,
        metric: Metric::TablePercent,
        window: ProportionWindow {
            min: 53.0,
            max: 65.0,
            near_margin: 5.0,
            reason: "Widely published lapidary rule of thumb for colored round brilliants.",
            source: "Lapidary rule of thumb (colored stones), not a formal grading standard.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Mid,
        metric: Metric::CrownAngle,
        window: ProportionWindow {
            min: 30.0,
            max: 40.0,
            near_margin: 3.0,
            reason: "Widely published 30-40 degree lapidary crown-angle rule of thumb.",
            source: "Lapidary rule of thumb (colored stones), not a formal grading standard.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Mid,
        metric: Metric::PavilionAngle,
        window: ProportionWindow {
            min: 40.0,
            max: 43.0,
            near_margin: 2.0,
            reason: "Widely published 40-43 degree lapidary pavilion-angle rule of thumb.",
            source: "Lapidary rule of thumb (colored stones), not a formal grading standard.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Mid,
        metric: Metric::TotalDepthPercent,
        window: ProportionWindow {
            min: 55.0,
            max: 70.0,
            near_margin: 5.0,
            reason: "Loose rule-of-thumb total-depth range for colored round brilliants.",
            source: "Lapidary rule of thumb (colored stones), not a formal grading standard.",
        },
    },
    Entry {
        shape: ShapeClass::Round,
        material: MaterialClass::Mid,
        metric: Metric::GirdleThicknessPercent,
        window: ProportionWindow {
            min: 1.0,
            max: 4.0,
            near_margin: 2.0,
            reason: "Loose rule-of-thumb girdle-thickness range for colored stones.",
            source: "Lapidary rule of thumb (colored stones), not a formal grading standard.",
        },
    },
];

/// The reference window for `shape`/`material`/`metric`.
///
/// `None` only when the table lacks
/// the generic [`ShapeClass::Round`]/[`MaterialClass::Mid`] row for `metric` that every
/// lookup falls back to, which it never does: every metric has one.
///
/// Fallback order (documented, not silent): an exact `(shape, material)` row
/// first; failing that, for [`MaterialClass::Low`] the [`ShapeClass::Round`] `Low` row for the
/// same metric (the pavilion angle of a low-index stone, which must clear its critical
/// angle); failing that, [`ShapeClass::Round`]'s own [`MaterialClass::Mid`] row
/// for the same metric -- the generic lapidary rule of thumb every non-Round
/// shape and every other material uses, per this module's own top doc
/// comment. Only [`MaterialClass::High`] on [`ShapeClass::Round`] has its own dedicated
/// rows for every metric.
#[must_use]
pub fn window_for(
    shape: ShapeClass,
    material: MaterialClass,
    metric: Metric,
) -> Option<&'static ProportionWindow> {
    WINDOWS
        .iter()
        .find(|e| e.shape == shape && e.material == material && e.metric == metric)
        .or_else(|| {
            WINDOWS.iter().find(|e| {
                material == MaterialClass::Low
                    && e.shape == ShapeClass::Round
                    && e.material == MaterialClass::Low
                    && e.metric == metric
            })
        })
        .or_else(|| {
            WINDOWS.iter().find(|e| {
                e.shape == ShapeClass::Round
                    && e.material == MaterialClass::Mid
                    && e.metric == metric
            })
        })
        .map(|e| &e.window)
}

/// Looks up `metric`'s window and classifies `value` against it.
///
/// Looks up `metric`'s window for `shape`/`material` (via [`window_for`]) and
/// classifies `value` against it. `None` only when [`window_for`] finds nothing,
/// which cannot happen while the `Round`/`Mid` fallback rows exist for every metric.
///
/// The band alone cannot know a stone's critical angle: for a pavilion angle use
/// [`verdict_for_index`], which does.
#[must_use]
pub fn verdict_for(
    shape: ShapeClass,
    material: MaterialClass,
    metric: Metric,
    value: f64,
) -> Option<(Verdict, &'static ProportionWindow)> {
    let window = window_for(shape, material, metric)?;
    Some((classify(value, window), window))
}

/// [`verdict_for`] for a stone of refractive index `n_d`: the band is
/// [`MaterialClass::from_ri`] of it, and a pavilion-angle window is raised above the stone's
/// own critical angle.
///
/// The pavilion window starts at least [`SAFE_MARGIN_DEG`] degrees over `asin(1 / n_d)`: a
/// window whose lower bound is lower is moved up to that, and its upper bound moves up with
/// it by the same amount, so a pavilion that windows is never `Within`. The other metrics
/// are [`verdict_for`]'s. The window is returned by value because it can be this stone's own.
#[must_use]
pub fn verdict_for_index(
    shape: ShapeClass,
    n_d: f64,
    metric: Metric,
    value: f64,
) -> Option<(Verdict, ProportionWindow)> {
    let mut window = *window_for(shape, MaterialClass::from_ri(n_d), metric)?;
    if metric == Metric::PavilionAngle && n_d.is_finite() && n_d > 1.0 {
        let floor = critical_angle_deg(n_d) + SAFE_MARGIN_DEG;
        if window.min < floor {
            let shift = floor - window.min;
            window = ProportionWindow {
                min: floor,
                max: window.max + shift,
                reason: "Pavilion window raised above the critical angle of this stone's index.",
                ..window
            };
        }
    }
    Some((classify(value, &window), window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_class_boundaries() {
        assert_eq!(MaterialClass::from_ri(1.54), MaterialClass::Low);
        assert_eq!(MaterialClass::from_ri(1.599), MaterialClass::Low);
        assert_eq!(MaterialClass::from_ri(1.6), MaterialClass::Mid);
        assert_eq!(MaterialClass::from_ri(1.76), MaterialClass::Mid);
        assert_eq!(MaterialClass::from_ri(1.799), MaterialClass::Mid);
        assert_eq!(MaterialClass::from_ri(1.8), MaterialClass::High);
        assert_eq!(MaterialClass::from_ri(2.417), MaterialClass::High);
    }

    #[test]
    fn classify_boundaries_are_inclusive_on_within() {
        let window = ProportionWindow {
            min: 40.0,
            max: 43.0,
            near_margin: 2.0,
            reason: "",
            source: "",
        };
        assert_eq!(classify(40.0, &window), Verdict::Within);
        assert_eq!(classify(43.0, &window), Verdict::Within);
        assert_eq!(classify(39.999, &window), Verdict::Near);
        assert_eq!(classify(38.0, &window), Verdict::Near);
        assert_eq!(classify(37.999, &window), Verdict::Outside);
        assert_eq!(classify(45.001, &window), Verdict::Outside);
        assert_eq!(classify(45.0, &window), Verdict::Near);
    }

    /// A round brilliant in sapphire (`n_d` 1.76, `MaterialClass::Mid`) at the
    /// standard 41-degree pavilion and 34.5-degree crown must read Within on both
    /// angle metrics.
    #[test]
    fn round_brilliant_in_sapphire_reads_within_for_standard_angles() {
        let material = MaterialClass::from_ri(1.76);
        assert_eq!(material, MaterialClass::Mid);
        let (pavilion_verdict, _) =
            verdict_for(ShapeClass::Round, material, Metric::PavilionAngle, 41.0).unwrap();
        assert_eq!(pavilion_verdict, Verdict::Within);
        let (crown_verdict, _) =
            verdict_for(ShapeClass::Round, material, Metric::CrownAngle, 34.5).unwrap();
        assert_eq!(crown_verdict, Verdict::Within);
    }

    /// A round brilliant diamond at the standard 41-degree pavilion must read
    /// Within against diamond's own tighter AGS/GIA window, and a shallow
    /// 38-degree pavilion must read Outside it (still a real cut, just not an
    /// "Excellent" one).
    #[test]
    fn round_brilliant_diamond_uses_its_own_tighter_window() {
        let material = MaterialClass::from_ri(2.417);
        assert_eq!(material, MaterialClass::High);
        let (good, window) =
            verdict_for(ShapeClass::Round, material, Metric::PavilionAngle, 41.2).unwrap();
        assert_eq!(good, Verdict::Within);
        assert!((window.min - 40.6).abs() < 1e-9);
        let (shallow, _) =
            verdict_for(ShapeClass::Round, material, Metric::PavilionAngle, 38.0).unwrap();
        assert_eq!(shallow, Verdict::Outside);
    }

    /// A pavilion has to clear the critical angle of its stone: a 41-degree pavilion in
    /// glass (critical angle 41.8) windows and must not read as `Within`, by the class alone
    /// or by the stone's own index; quartz at 43 and fluorite at 47 are fine.
    #[test]
    fn a_low_index_pavilion_is_judged_against_the_critical_angle() {
        let low = MaterialClass::from_ri(1.50);
        assert_eq!(low, MaterialClass::Low);
        let (by_class, _) = verdict_for(ShapeClass::Round, low, Metric::PavilionAngle, 41.0)
            .expect("every metric has a window");
        assert_ne!(by_class, Verdict::Within);
        let (glass, window) =
            verdict_for_index(ShapeClass::Round, 1.50, Metric::PavilionAngle, 41.0)
                .expect("every metric has a window");
        assert_eq!(glass, Verdict::Outside);
        assert!(window.min >= critical_angle_deg(1.50) + SAFE_MARGIN_DEG - 1e-9);
        let (quartz, _) = verdict_for_index(ShapeClass::Round, 1.544, Metric::PavilionAngle, 43.0)
            .expect("every metric has a window");
        assert_eq!(quartz, Verdict::Within);
        let (fluorite_low, _) =
            verdict_for_index(ShapeClass::Round, 1.434, Metric::PavilionAngle, 45.0)
                .expect("every metric has a window");
        assert_eq!(fluorite_low, Verdict::Near);
        let (fluorite, _) =
            verdict_for_index(ShapeClass::Round, 1.434, Metric::PavilionAngle, 47.0)
                .expect("every metric has a window");
        assert_eq!(fluorite, Verdict::Within);
        // A non-Round shape uses the same low-index pavilion row.
        let (cushion, _) = verdict_for(ShapeClass::CushionOval, low, Metric::PavilionAngle, 41.0)
            .expect("every metric has a window");
        assert_ne!(cushion, Verdict::Within);
    }

    /// The index-aware verdict leaves every window the stone clears as it is: diamond and
    /// sapphire read exactly as the band does, and the other metrics are not touched.
    #[test]
    fn the_index_aware_verdict_agrees_with_the_band_where_the_critical_angle_is_cleared() {
        for (n, value) in [(2.417, 41.2), (1.76, 41.0), (1.76, 38.0)] {
            let class = MaterialClass::from_ri(n);
            let (by_class, window) =
                verdict_for(ShapeClass::Round, class, Metric::PavilionAngle, value).unwrap();
            let (by_index, own) =
                verdict_for_index(ShapeClass::Round, n, Metric::PavilionAngle, value).unwrap();
            assert_eq!(by_class, by_index, "n={n} value={value}");
            assert!((window.min - own.min).abs() < 1e-12 && (window.max - own.max).abs() < 1e-12);
        }
        let (crown, _) =
            verdict_for_index(ShapeClass::Round, 1.50, Metric::CrownAngle, 34.5).unwrap();
        assert_eq!(crown, Verdict::Within);
    }

    /// A non-finite index has no band: it reads as the generic one, not as `High`.
    #[test]
    fn a_non_finite_index_reads_as_the_generic_band() {
        assert_eq!(MaterialClass::from_ri(f64::NAN), MaterialClass::Mid);
        assert_eq!(MaterialClass::from_ri(f64::INFINITY), MaterialClass::Mid);
        assert_eq!(
            MaterialClass::from_ri(f64::NEG_INFINITY),
            MaterialClass::Mid
        );
    }

    /// The text shown to the user claims no grade it does not carry. No reason quotes
    /// the "Excellent" grade, every High-band reason says the band is "index 1.8 and above"
    /// (spessartine, zircon and CZ read it too, not only diamond), and the one source that
    /// quotes a grading range gives its figures, which are the row's own.
    #[test]
    fn window_texts_name_their_band_and_claim_no_grade_the_row_does_not_hold() {
        let high: Vec<&Entry> = WINDOWS
            .iter()
            .filter(|entry| entry.material == MaterialClass::High)
            .collect();
        assert_eq!(high.len(), 5, "one High row per metric");
        for entry in WINDOWS {
            assert!(
                !entry.window.reason.contains("Excellent"),
                "{:?}: {}",
                entry.metric,
                entry.window.reason
            );
            assert_ne!(entry.window.source, "");
        }
        for entry in &high {
            assert!(
                entry.window.reason.contains("index 1.8 and above"),
                "{:?}: {}",
                entry.metric,
                entry.window.reason
            );
        }
        let pavilion = high
            .iter()
            .find(|entry| entry.metric == Metric::PavilionAngle)
            .expect("a High pavilion row");
        assert!(
            pavilion.window.source.contains(&format!(
                "{:.1} to {:.1}",
                pavilion.window.min, pavilion.window.max
            )),
            "{}",
            pavilion.window.source
        );
    }

    /// Every non-Round shape falls back to the generic Round/Mid lapidary
    /// window for every metric -- never silently `None`.
    #[test]
    fn non_round_shapes_fall_back_to_the_generic_lapidary_window() {
        for shape in [
            ShapeClass::CushionOval,
            ShapeClass::StepEmerald,
            ShapeClass::Trillion,
            ShapeClass::Other,
        ] {
            for metric in [
                Metric::TablePercent,
                Metric::CrownAngle,
                Metric::PavilionAngle,
                Metric::TotalDepthPercent,
                Metric::GirdleThicknessPercent,
            ] {
                let window = window_for(shape, MaterialClass::High, metric);
                assert!(window.is_some(), "{shape:?}/{metric:?} must fall back");
            }
        }
    }
}
