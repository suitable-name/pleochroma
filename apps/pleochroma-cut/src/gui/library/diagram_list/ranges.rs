//! The scale and the position of the four range sliders of the filter panel.

use super::choices::Filters;
use crate::{LibraryModel, MainWindow};
use pleochroma::cast::f64_to_f32;
use pleochroma_vault::model::filter::AttributeRanges;
use slint::ComponentHandle;

/// The scale of one range slider: two finite numbers, the lower one first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RangeBounds {
    low: f32,
    high: f32,
}

impl RangeBounds {
    /// `None` when an end is not finite as an `f32` or the ends are the wrong way round.
    #[must_use]
    pub(super) const fn checked(low: f32, high: f32) -> Option<Self> {
        if low.is_finite() && high.is_finite() && low <= high {
            Some(Self { low, high })
        } else {
            None
        }
    }

    /// `value`, moved onto the nearer end when it lies outside the scale.
    #[must_use]
    pub(super) const fn clamp(self, value: f32) -> f32 {
        value.clamp(self.low, self.high)
    }
}

/// One of the four attributes that have a range slider.
#[derive(Clone, Copy)]
enum Attribute {
    RefractiveIndex,
    LwRatio,
    Volume,
    Facets,
}

/// What the window holds for one slider. The pairs are the lower and the upper end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slider {
    bounds: (f32, f32),
    filter: (f32, f32),
    explicit: (bool, bool),
}

impl Attribute {
    const ALL: [Self; 4] = [
        Self::RefractiveIndex,
        Self::LwRatio,
        Self::Volume,
        Self::Facets,
    ];

    /// The name of the slider in the panel.
    const fn label(self) -> &'static str {
        match self {
            Self::RefractiveIndex => "Refractive Index",
            Self::LwRatio => "L/W Ratio",
            Self::Volume => "Volume",
            Self::Facets => "Facet Count",
        }
    }

    fn read(self, model: &LibraryModel<'_>) -> Slider {
        match self {
            Self::RefractiveIndex => Slider {
                bounds: (model.get_ri_bounds_min(), model.get_ri_bounds_max()),
                filter: (model.get_ri_filter_min(), model.get_ri_filter_max()),
                explicit: (model.get_ri_min_explicit(), model.get_ri_max_explicit()),
            },
            Self::LwRatio => Slider {
                bounds: (model.get_lw_bounds_min(), model.get_lw_bounds_max()),
                filter: (model.get_lw_filter_min(), model.get_lw_filter_max()),
                explicit: (model.get_lw_min_explicit(), model.get_lw_max_explicit()),
            },
            Self::Volume => Slider {
                bounds: (model.get_volume_bounds_min(), model.get_volume_bounds_max()),
                filter: (model.get_volume_filter_min(), model.get_volume_filter_max()),
                explicit: (
                    model.get_volume_min_explicit(),
                    model.get_volume_max_explicit(),
                ),
            },
            Self::Facets => Slider {
                bounds: (model.get_facets_bounds_min(), model.get_facets_bounds_max()),
                filter: (model.get_facets_filter_min(), model.get_facets_filter_max()),
                explicit: (
                    model.get_facets_min_explicit(),
                    model.get_facets_max_explicit(),
                ),
            },
        }
    }

    fn write(self, model: &LibraryModel<'_>, slider: Slider) {
        let Slider {
            bounds,
            filter,
            explicit,
        } = slider;
        match self {
            Self::RefractiveIndex => {
                model.set_ri_bounds_min(bounds.0);
                model.set_ri_bounds_max(bounds.1);
                model.set_ri_filter_min(filter.0);
                model.set_ri_filter_max(filter.1);
                model.set_ri_min_explicit(explicit.0);
                model.set_ri_max_explicit(explicit.1);
            }
            Self::LwRatio => {
                model.set_lw_bounds_min(bounds.0);
                model.set_lw_bounds_max(bounds.1);
                model.set_lw_filter_min(filter.0);
                model.set_lw_filter_max(filter.1);
                model.set_lw_min_explicit(explicit.0);
                model.set_lw_max_explicit(explicit.1);
            }
            Self::Volume => {
                model.set_volume_bounds_min(bounds.0);
                model.set_volume_bounds_max(bounds.1);
                model.set_volume_filter_min(filter.0);
                model.set_volume_filter_max(filter.1);
                model.set_volume_min_explicit(explicit.0);
                model.set_volume_max_explicit(explicit.1);
            }
            Self::Facets => {
                model.set_facets_bounds_min(bounds.0);
                model.set_facets_bounds_max(bounds.1);
                model.set_facets_filter_min(filter.0);
                model.set_facets_filter_max(filter.1);
                model.set_facets_min_explicit(explicit.0);
                model.set_facets_max_explicit(explicit.1);
            }
        }
    }

    /// The scale that `ranges` gives this slider; `None` when its pair is no range.
    fn bounds_in(self, ranges: &AttributeRanges) -> Option<RangeBounds> {
        let pair = |(low, high): (f64, f64)| (f64_to_f32(low), f64_to_f32(high));
        let (low, high) = match self {
            Self::RefractiveIndex => pair(ranges.ri),
            Self::LwRatio => pair(ranges.lw_ratio),
            Self::Volume => pair(ranges.volume),
            Self::Facets => (facet_f32(ranges.facets.0), facet_f32(ranges.facets.1)),
        };
        RangeBounds::checked(low, high)
    }
}

/// A catalogue facet-count bound as the `f32` a Slint slider property takes. Facet counts are
/// small whole numbers; a value outside `i32` is clamped to its range.
fn facet_f32(count: i64) -> f32 {
    let count = count.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    f64_to_f32(f64::from(i32::try_from(count).unwrap_or_default()))
}

/// Clamps a filter's `current` `(min, max)` into the attribute's new `bounds`. When the
/// bounds widen, an in-range filter value is unchanged. Only a narrowing moves a value, and
/// then only as far as needed to stay valid.
fn clamp_filter_range(current: (f32, f32), bounds: RangeBounds) -> (f32, f32) {
    let min = bounds.clamp(current.0);
    let max = bounds.clamp(current.1);
    // Clamping each side independently can invert the pair when the bounds moved past one
    // side of the filter, so collapse it to a single point.
    if min > max { (max, max) } else { (min, max) }
}

/// Carries a filter pair over a change of the attribute's bounds.
///
/// An end that sat on its old bound was not filtering; it moves to the new bound, so growing
/// bounds (an import with a larger volume) do not leave the old maximum behind as a hidden
/// restriction. An end the cutter narrowed is kept, clamped into the new bounds, and so is an
/// end he set on the edge deliberately (`explicit`): that one is a bound, not an untouched edge.
fn carry_filter_range(
    current: (f32, f32),
    old_bounds: (f32, f32),
    new_bounds: RangeBounds,
    explicit: (bool, bool),
) -> (f32, f32) {
    let on_edge = |value: f32, edge: f32| (value - edge).abs() < 1e-6;
    let min = if !explicit.0 && on_edge(current.0, old_bounds.0) {
        new_bounds.low
    } else {
        current.0
    };
    let max = if !explicit.1 && on_edge(current.1, old_bounds.1) {
        new_bounds.high
    } else {
        current.1
    };
    clamp_filter_range((min, max), new_bounds)
}

/// The slider after a new scale. Without one the old scale stays.
fn next(old: Slider, wanted: Option<RangeBounds>, filters: Filters) -> Slider {
    let bounds = wanted.map_or(old.bounds, |new| (new.low, new.high));
    match (wanted, filters) {
        (_, Filters::Reset) => Slider {
            bounds,
            filter: bounds,
            explicit: (false, false),
        },
        (Some(new), Filters::Kept) => Slider {
            bounds,
            filter: carry_filter_range(old.filter, old.bounds, new, old.explicit),
            explicit: old.explicit,
        },
        (None, Filters::Kept) => old,
    }
}

/// Shows the scale of `ranges`. Returns the labels of the attributes whose pair cannot be used.
///
/// [`Filters::Reset`] is for a library that has just been opened: every filter at its full
/// range. [`Filters::Kept`] is for a refresh of the same library and keeps the cutter's
/// filters. Reset Filters works in Slint (`LibraryModel.reset_filters`).
#[must_use]
pub(in crate::gui::library) fn apply(
    ui: &MainWindow,
    ranges: &AttributeRanges,
    filters: Filters,
) -> Vec<&'static str> {
    let model = ui.global::<LibraryModel>();
    let mut unusable = Vec::new();
    for attribute in Attribute::ALL {
        let bounds = attribute.bounds_in(ranges);
        if bounds.is_none() {
            unusable.push(attribute.label());
        }
        attribute.write(&model, next(attribute.read(&model), bounds, filters));
    }
    unusable
}

#[cfg(test)]
mod tests {
    use super::{
        Attribute, Filters, RangeBounds, Slider, apply, carry_filter_range, clamp_filter_range,
        facet_f32, next,
    };
    use crate::{LibraryModel, MainWindow};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::model::filter::AttributeRanges;
    use slint::ComponentHandle;
    use std::{cell::Cell, rc::Rc};

    fn close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    #[test]
    fn ri_match_starts_at_the_current_material() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let changes = Rc::new(Cell::new(0));
            let counted = Rc::clone(&changes);
            library.on_filters_changed(move || counted.set(counted.get() + 1));
            library.set_ri_material_default(1.72);
            library.set_ri_tolerance_center(0.3);
            let toggle = |enabled: bool, center: f32| {
                let before = changes.get();
                library.invoke_toggle_ri_match();
                assert_eq!(library.get_ri_tolerance_enabled(), enabled);
                close(library.get_ri_tolerance_center(), center);
                assert_eq!(changes.get(), before + 1);
            };
            let bounds = |low: f32, high: f32| {
                library.set_ri_bounds_min(low);
                library.set_ri_bounds_max(high);
            };

            bounds(0.0, 0.0);
            close(library.invoke_ri_center_for(1.72), 1.72);
            toggle(true, 1.72);
            toggle(false, 1.72);

            bounds(1.54, 1.76);
            toggle(true, 1.72);
            toggle(false, 1.72);

            bounds(1.54, 1.60);
            toggle(true, 1.60);
            toggle(false, 1.60);
            bounds(1.80, 1.90);
            toggle(true, 1.80);
            toggle(false, 1.80);

            library.set_ri_center_chosen(true);
            library.set_ri_tolerance_center(1.6);
            bounds(1.54, 1.76);
            toggle(true, 1.6);
        });
    }

    #[test]
    fn the_scale_of_the_library_never_writes_ri_match() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            library.set_ri_tolerance_center(1.72);
            library.set_ri_tolerance_value(0.02);
            for (ri, filters) in [
                ((0.0, 0.0), Filters::Reset),
                ((1.54, 1.76), Filters::Kept),
                ((1.54, 1.545), Filters::Reset),
            ] {
                let ranges = AttributeRanges { ri, ..sound() };
                assert_eq!(apply(&ui, &ranges, filters), [] as [&str; 0]);
                close(library.get_ri_tolerance_center(), 1.72);
                close(library.get_ri_tolerance_value(), 0.02);
                let wanted = Attribute::RefractiveIndex
                    .bounds_in(&ranges)
                    .expect("a range");
                close(library.get_ri_bounds_min(), wanted.low);
                close(library.get_ri_bounds_max(), wanted.high);
            }
        });
    }

    #[test]
    fn reset_filters_puts_ri_match_back() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            for ((low, high), center, tolerance) in [
                ((0.0, 0.0), 1.72, 0.02),
                ((1.54, 1.76), 1.72, 0.02),
                ((1.60, 1.61), 1.61, 0.005),
                ((1.60, 1.60), 1.60, 0.001),
            ] {
                library.set_ri_center_chosen(true);
                library.set_ri_tolerance_center(1.6);
                library.set_ri_tolerance_value(0.3);
                library.set_ri_tolerance_enabled(true);
                library.set_ri_material_default(1.72);
                library.set_ri_bounds_min(low);
                library.set_ri_bounds_max(high);

                library.invoke_reset_filters();

                assert!(!library.get_ri_center_chosen(), "{low} {high}");
                assert!(!library.get_ri_tolerance_enabled(), "{low} {high}");
                close(library.get_ri_tolerance_center(), center);
                close(library.get_ri_tolerance_value(), tolerance);
            }
        });
    }

    fn bounds(low: f32, high: f32) -> RangeBounds {
        RangeBounds::checked(low, high).expect("a range")
    }

    fn sound() -> AttributeRanges {
        AttributeRanges {
            ri: (1.5, 1.8),
            lw_ratio: (1.0, 2.0),
            volume: (1.0, 5.0),
            facets: (10, 90),
            left_out: Vec::new(),
        }
    }

    fn with_facets(facets: (i64, i64)) -> AttributeRanges {
        AttributeRanges { facets, ..sound() }
    }

    #[test]
    fn a_scale_is_two_finite_numbers_in_order() {
        for (low, high) in [(1.0, 2.0), (1.5, 1.5), (0.0, 0.0)] {
            assert!(RangeBounds::checked(low, high).is_some(), "{low} {high}");
        }
        for (low, high) in [
            (2.0, 1.0),
            (f32::NAN, 1.8),
            (1.0, f32::NAN),
            (1.0, f32::INFINITY),
            (f32::NEG_INFINITY, 1.0),
        ] {
            assert_eq!(RangeBounds::checked(low, high), None, "{low} {high}");
        }
        for (value, expected) in [(0.5, 1.0), (1.0, 1.0), (1.4, 1.4), (2.0, 2.0), (3.0, 2.0)] {
            assert_eq!(bounds(1.0, 2.0).clamp(value), expected, "{value}");
        }
    }

    #[test]
    fn a_pair_that_is_no_range_changes_no_slider_and_never_panics() {
        const BAD: [(f64, f64); 5] = [
            (2.0, 1.0),
            (f64::NAN, 1.8),
            (1.0, f64::NAN),
            (1.0, f64::INFINITY),
            // Finite here, infinite as an `f32`.
            (1e300, 1e301),
        ];
        let old = Slider {
            bounds: (1.0, 5.0),
            filter: (2.0, 4.0),
            explicit: (true, false),
        };
        for attribute in Attribute::ALL {
            let cases: Vec<AttributeRanges> = match attribute {
                Attribute::RefractiveIndex => BAD
                    .iter()
                    .map(|&ri| AttributeRanges { ri, ..sound() })
                    .collect(),
                Attribute::LwRatio => BAD
                    .iter()
                    .map(|&lw_ratio| AttributeRanges { lw_ratio, ..sound() })
                    .collect(),
                Attribute::Volume => BAD
                    .iter()
                    .map(|&volume| AttributeRanges { volume, ..sound() })
                    .collect(),
                Attribute::Facets => vec![with_facets((9, 3))],
            };
            for ranges in cases {
                let wanted = attribute.bounds_in(&ranges);
                assert_eq!(wanted, None, "{ranges:?}");
                assert_eq!(next(old, wanted, Filters::Kept), old);
                assert_eq!(
                    next(old, wanted, Filters::Reset),
                    Slider {
                        bounds: (1.0, 5.0),
                        filter: (1.0, 5.0),
                        explicit: (false, false),
                    }
                );
            }
        }
    }

    #[test]
    fn a_sound_pair_carries_the_filters_as_before() {
        let old = Slider {
            bounds: (1.0, 5.0),
            filter: (1.0, 4.0),
            explicit: (false, false),
        };
        let wanted = RangeBounds::checked(0.5, 9.0);
        assert_eq!(
            next(old, wanted, Filters::Kept),
            Slider {
                bounds: (0.5, 9.0),
                filter: (0.5, 4.0),
                explicit: (false, false),
            }
        );
        assert_eq!(
            next(old, wanted, Filters::Reset),
            Slider {
                bounds: (0.5, 9.0),
                filter: (0.5, 9.0),
                explicit: (false, false),
            }
        );

        let ranges = AttributeRanges {
            ri: (1.54, 1.76),
            lw_ratio: (1.0, 1.4),
            volume: (0.2, 0.5),
            facets: (57, 90),
            left_out: Vec::new(),
        };
        for (attribute, expected) in Attribute::ALL.into_iter().zip([
            bounds(1.54, 1.76),
            bounds(1.0, 1.4),
            bounds(0.2, 0.5),
            bounds(57.0, 90.0),
        ]) {
            assert_eq!(
                attribute.bounds_in(&ranges),
                Some(expected),
                "{}",
                attribute.label()
            );
        }
    }

    /// Facet counts are small whole numbers; a value outside `i32` is clamped to its range.
    #[test]
    fn a_facet_bound_outside_i32_is_clamped() {
        assert_eq!(facet_f32(57), 57.0);
        assert_eq!(facet_f32(i64::MAX), 2_147_483_647.0);
        assert_eq!(facet_f32(i64::MIN), -2_147_483_648.0);
    }

    /// A filter end on the old bound follows a grown bound, a narrowed end stays.
    #[test]
    fn a_filter_end_on_the_old_bound_follows_growing_bounds() {
        for (current, new, expected) in [
            ((1.0, 5.0), bounds(0.5, 9.0), (0.5, 9.0)),
            ((2.0, 5.0), bounds(0.5, 9.0), (2.0, 9.0)),
            ((1.0, 4.0), bounds(0.5, 9.0), (0.5, 4.0)),
            ((1.0, 4.0), bounds(1.5, 3.0), (1.5, 3.0)),
        ] {
            assert_eq!(
                carry_filter_range(current, (1.0, 5.0), new, (false, false)),
                expected,
                "{current:?}"
            );
        }
    }

    /// An end the cutter set on the edge deliberately stays a bound when the data bounds
    /// grow; only the untouched end follows them.
    #[test]
    fn an_explicit_end_on_the_old_bound_stays_when_bounds_grow() {
        for (new, explicit, expected) in [
            (bounds(0.5, 9.0), (true, false), (1.0, 9.0)),
            (bounds(0.5, 9.0), (false, true), (0.5, 5.0)),
            // An explicit end is still clamped into narrower bounds.
            (bounds(2.0, 3.0), (true, true), (2.0, 3.0)),
        ] {
            assert_eq!(
                carry_filter_range((1.0, 5.0), (1.0, 5.0), new, explicit),
                expected,
                "{explicit:?}"
            );
        }
    }

    #[test]
    fn clamp_filter_range_leaves_an_already_inside_filter_untouched() {
        // The common case: an import widened the catalogue's own bounds,
        // but the cutter's existing filter is still inside them and must not move.
        assert_eq!(
            clamp_filter_range((1.5, 2.0), bounds(1.3, 2.9)),
            (1.5, 2.0)
        );
    }

    #[test]
    fn clamp_filter_range_pulls_an_out_of_range_bound_back_in() {
        assert_eq!(
            clamp_filter_range((1.0, 3.5), bounds(1.3, 2.9)),
            (1.3, 2.9)
        );
    }

    #[test]
    fn clamp_filter_range_never_produces_an_inverted_min_max() {
        // Both `min` and `max` sit above the new (narrowed) bounds.
        assert_eq!(
            clamp_filter_range((5.0, 6.0), bounds(1.0, 2.0)),
            (2.0, 2.0)
        );
    }

    #[test]
    fn each_attribute_reads_and_writes_its_own_slider() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let slider = |bounds, filter, explicit| Slider {
                bounds,
                filter,
                explicit,
            };
            let written = [
                slider((1.0, 2.0), (1.25, 1.75), (true, false)),
                slider((1.0, 3.0), (1.5, 2.5), (false, true)),
                slider((0.0, 8.0), (2.0, 4.0), (true, true)),
                slider((10.0, 90.0), (20.0, 40.0), (false, false)),
            ];
            for (attribute, value) in Attribute::ALL.into_iter().zip(written) {
                attribute.write(&library, value);
            }
            for (attribute, value) in Attribute::ALL.into_iter().zip(written) {
                assert_eq!(attribute.read(&library), value, "{}", attribute.label());
            }

            let full = |low: f32, high: f32| slider((low, high), (low, high), (false, false));
            let shown = || Attribute::ALL.map(|attribute| attribute.read(&library));
            assert_eq!(apply(&ui, &sound(), Filters::Reset), [] as [&str; 0]);
            assert_eq!(
                shown(),
                [
                    full(1.5, 1.8),
                    full(1.0, 2.0),
                    full(1.0, 5.0),
                    full(10.0, 90.0)
                ]
            );

            let partly = AttributeRanges {
                ri: (1.4, 2.0),
                lw_ratio: (f64::NAN, 1.0),
                volume: (2.0, 1.0),
                facets: (5, 120),
                left_out: Vec::new(),
            };
            assert_eq!(
                apply(&ui, &partly, Filters::Kept),
                ["L/W Ratio", "Volume"]
            );
            assert_eq!(
                shown(),
                [
                    full(1.4, 2.0),
                    full(1.0, 2.0),
                    full(1.0, 5.0),
                    full(5.0, 120.0)
                ]
            );
        });
    }

    #[test]
    fn a_refresh_keeps_a_narrowed_range_and_reset_opens_it() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let shown = || {
                (
                    library.get_facets_filter_max(),
                    library.get_facets_bounds_max(),
                )
            };
            let ranges = |facets, filters| apply(&ui, &with_facets(facets), filters);

            assert_eq!(ranges((10, 90), Filters::Reset), [] as [&str; 0]);
            library.set_facets_filter_max(40.0);
            assert_eq!(ranges((10, 120), Filters::Kept), [] as [&str; 0]);
            assert_eq!(shown(), (40.0, 120.0));

            library.invoke_reset_filters();
            assert_eq!(shown(), (120.0, 120.0));

            library.set_facets_filter_max(40.0);
            library.set_facets_max_explicit(true);
            assert_eq!(ranges((20, 150), Filters::Reset), [] as [&str; 0]);
            assert_eq!(shown(), (150.0, 150.0));
            assert_eq!(library.get_facets_filter_min(), 20.0);
            assert!(!library.get_facets_max_explicit());
        });
    }
}
