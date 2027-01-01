//! Readout and diagnostic caption layout at video resolutions.

use super::*;
use crate::gui::tilt::video_export::params::frame_poses;
use pleochroma::cast::f64_to_f32;
use pleochroma_solid::text::box_at;

impl OverlayText {
    /// How many texts were shaped so far.
    fn shaped_runs(&self) -> u64 {
        self.typesetter.stats().shaped_runs
    }
}

const RESOLUTIONS: [(u32, u32); 5] = [
    (128, 128),
    (256, 256),
    (512, 512),
    (1920, 1080),
    (3840, 2160),
];

/// A frame of `width x height`, opaque mid-grey.
fn grey(width: u32, height: u32) -> Vec<u8> {
    [90, 90, 90, 255]
        .iter()
        .copied()
        .cycle()
        .take((width * height * 4) as usize)
        .collect()
}

/// The layout of [`plan_overlay`], [`OverlayLayout::NumbersOnly`] when nothing fits or no
/// metric is selected.
fn select_overlay_layout(
    text: &mut OverlayText,
    width: u32,
    height: u32,
    metric_count: usize,
) -> OverlayLayout {
    plan_overlay(text, width, height, metric_count)
        .map_or(OverlayLayout::NumbersOnly, |plan| plan.layout)
}

/// The format of a sweep in steps of 0.1 degrees: one decimal.
fn tenths() -> AngleFormat {
    AngleFormat::for_sweep(-90.0, 90.0, 0.1)
}

/// The pixels where `after` differs from `before`, as `(x, y)`.
fn changed(before: &[u8], after: &[u8], width: u32) -> Vec<(u32, u32)> {
    before
        .chunks(4)
        .zip(after.chunks(4))
        .enumerate()
        .filter(|(_, (old, new))| old != new)
        .map(|(i, _)| {
            let i = u32::try_from(i).expect("a pixel index fits");
            (i % width, i / width)
        })
        .collect()
}

/// The rows stand one below the other, so the width of the frame decides the labels, whatever
/// the number of readings.
#[test]
fn each_frame_size_gets_its_layout_whatever_the_number_of_readings() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for (width, height, expected) in [
        (48, 128, OverlayLayout::NumbersOnly),
        (128, 128, OverlayLayout::ShortLabels),
        (256, 256, OverlayLayout::FullLabels),
        (512, 512, OverlayLayout::FullLabels),
        (1920, 1080, OverlayLayout::FullLabels),
        (3840, 2160, OverlayLayout::FullLabels),
    ] {
        for count in 1..=5 {
            assert_eq!(
                select_overlay_layout(&mut text, width, height, count),
                expected,
                "{width}x{height}, {count} readings"
            );
        }
    }
}

#[test]
fn zero_metrics_is_always_numbers_only() {
    assert_eq!(
        select_overlay_layout(
            &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
            3840,
            2160,
            0
        ),
        OverlayLayout::NumbersOnly
    );
}

/// The rows are stacked, so on a 128x128 frame
/// (7 px capitals, rows about 66 px wide, five rows about 64 px high) the short labels fit; the
/// old width budget counted the five rows side by side and fell back to numbers.
#[test]
fn a_tiny_128px_frame_with_many_metrics_keeps_short_labels() {
    assert_eq!(
        select_overlay_layout(
            &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
            128,
            128,
            5
        ),
        OverlayLayout::ShortLabels
    );
}

/// Numbers only where even the short labels do not fit the width of a stacked row.
#[test]
fn a_frame_too_narrow_for_short_labels_falls_back_to_numbers_only() {
    assert_eq!(
        select_overlay_layout(&mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"), 48, 128, 5),
        OverlayLayout::NumbersOnly
    );
}

#[test]
fn a_4k_frame_with_one_metric_affords_full_labels() {
    assert_eq!(
        select_overlay_layout(
            &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
            3840,
            2160,
            1
        ),
        OverlayLayout::FullLabels
    );
}

const fn rank(layout: OverlayLayout) -> u8 {
    match layout {
        OverlayLayout::NumbersOnly => 0,
        OverlayLayout::ShortLabels => 1,
        OverlayLayout::FullLabels => 2,
    }
}

/// More metrics at the SAME resolution must never pick a richer layout than fewer
/// metrics -- adding a metric only ever tightens the budget.
#[test]
fn more_metrics_never_yields_a_richer_layout_at_the_same_resolution() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for (w, h) in RESOLUTIONS {
        let mut previous = u8::MAX;
        for count in 1..=5 {
            let rank_now = rank(select_overlay_layout(&mut text, w, h, count));
            assert!(
                rank_now <= previous,
                "at {w}x{h}, {count} metrics picked a richer layout than {} metrics",
                count - 1
            );
            previous = rank_now;
        }
    }
}

/// A higher resolution at the SAME metric count must never pick a poorer layout
/// than a lower one -- more width only ever loosens the budget.
#[test]
fn higher_resolution_never_yields_a_poorer_layout_for_the_same_metric_count() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for count in 1..=5 {
        let mut previous = 0u8;
        for (w, h) in RESOLUTIONS {
            let rank_now = rank(select_overlay_layout(&mut text, w, h, count));
            assert!(
                rank_now >= previous,
                "{w}x{h} at {count} metrics regressed below a smaller resolution"
            );
            previous = rank_now;
        }
    }
}

/// The cap height of the readout and of the caption is the stated fraction of the frame's
/// height on a large frame (within a pixel) and never under the 7 px floor on a small one.
///
/// Fails when the sizes are not tied to the frame (a fixed 7 px glyph on a 4K frame) or the
/// floor is gone.
#[test]
fn the_cap_height_is_the_fraction_of_the_height_and_never_under_the_floor() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for (fraction, cap_of) in [
        (READOUT_CAP_FRACTION, 2160.0 * READOUT_CAP_FRACTION),
        (CAPTION_CAP_FRACTION, 2160.0 * CAPTION_CAP_FRACTION),
    ] {
        let run = text.shape("H", cap_height_for(2160, fraction));
        assert!(
            (run.cap_height - cap_of).abs() <= 1.0,
            "cap {} against {cap_of}",
            run.cap_height
        );
        for height in [1_u32, 128, 180, 4320] {
            let run = text.shape("H", cap_height_for(height, fraction));
            assert!(
                run.cap_height >= MIN_CAP_HEIGHT_PX - 1.0e-3,
                "{height}: {}",
                run.cap_height
            );
        }
    }
}

/// The caption's lines are set with capitals the stated fraction of the frame's height high,
/// read from the runs `caption_layout` itself shaped. Fails when `caption_layout` shapes at
/// a fixed size (such as 7 px) and not from the frame's height.
#[test]
fn the_caption_lines_have_the_fraction_of_the_height_as_cap_height() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for height in [1080_u32, 2160] {
        let layout = caption_layout(&mut text, height * 16 / 9, height).expect("a caption");
        let wanted = height as f32 * CAPTION_CAP_FRACTION;
        assert_ne!(layout.lines.len(), 0, "the caption has lines");
        for (run, _) in &layout.lines {
            assert!(
                (run.cap_height - wanted).abs() <= 1.0,
                "{height}: cap {} against {wanted}",
                run.cap_height
            );
        }
    }
}

/// The readout's rows take the stated fraction of the frame's height: on a 4K frame the
/// backing bar of one reading starts at the pad and is one line pitch high, both worked out
/// from the capitals' height. Fails when the readout is set at a fixed size.
#[test]
fn the_readout_bar_is_as_high_as_the_fraction_of_the_height_says() {
    let (width, height) = (3840_u32, 2160_u32);
    let before = grey(width, height);
    let mut after = before.clone();
    draw_overlay(
        &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
        &mut after,
        width,
        height,
        &[MetricReading {
            metric: Metric::Brilliance,
            value: 42.3,
        }],
        tenths(),
    );
    let touched = changed(&before, &after, width);
    let cap = height as f32 * READOUT_CAP_FRACTION;
    let pad = (cap / 2.0).round().max(1.0);
    let line = (cap * LINE_PITCH).round();
    let top = touched.iter().map(|&(_, y)| y).min().expect("it draws");
    let bottom = touched.iter().map(|&(_, y)| y).max().expect("it draws");
    assert_eq!(top, ceil_pixels(pad), "the bar starts at the pad");
    assert_eq!(
        bottom + 1,
        ceil_pixels(pad) + ceil_pixels(line),
        "the bar is one line pitch high"
    );
}

/// The caption lies inside its strip, and the strip inside the frame, on the smallest and the
/// largest frame; everything the draw changes is inside the strip. Fails when the strip is a
/// fixed 20 px or a line is cut at the frame edge.
#[test]
fn the_caption_lies_inside_its_strip_and_the_strip_inside_the_frame() {
    for (width, height) in [(320_u32, 180_u32), (3840, 2160), (128, 128)] {
        let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
        let layout = caption_layout(&mut text, width, height)
            .unwrap_or_else(|| panic!("{width}x{height} has a caption"));
        assert!(
            layout.strip_top + layout.strip_height == height,
            "{width}x{height}"
        );
        let (strip_top, strip_bottom) = (layout.strip_top as f32, height as f32);
        for (run, pen) in &layout.lines {
            let (left, top, right, bottom) = box_at(run, *pen);
            assert!(
                left >= 0.0 && right <= width as f32,
                "{width}x{height}: {left}..{right}"
            );
            assert!(
                top >= strip_top && bottom <= strip_bottom,
                "{width}x{height}: {top}..{bottom} outside {strip_top}..{strip_bottom}"
            );
        }
        let before = grey(width, height);
        let mut after = before.clone();
        draw_diagnostic_caption(&mut text, &mut after, width, height);
        let touched = changed(&before, &after, width);
        assert!(!touched.is_empty(), "{width}x{height}: the caption draws");
        assert!(
            touched.iter().all(|&(_, y)| y >= layout.strip_top),
            "{width}x{height}: a pixel above the strip changed"
        );
    }
}

/// A wide frame prints both caption lines and a narrow one the short caption; the
/// disclaimer never runs off the frame.
#[test]
fn the_caption_text_follows_the_width() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    let wide = caption_layout(&mut text, 3840, 2160).expect("a caption");
    assert_eq!(wide.lines.len(), 2);
    let narrow = caption_layout(&mut text, 128, 128).expect("a caption");
    assert_eq!(narrow.lines.len(), 1);
}

/// The readout rows lie inside the frame and in the frame's top-left corner, at every size.
#[test]
fn the_readout_changes_only_pixels_inside_the_frame_and_its_bars() {
    let readings = [
        MetricReading {
            metric: Metric::Brilliance,
            value: 42.3,
        },
        MetricReading {
            metric: Metric::Angle,
            value: -12.3,
        },
    ];
    for (width, height) in RESOLUTIONS {
        let before = grey(width, height);
        let mut after = before.clone();
        draw_overlay(
            &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
            &mut after,
            width,
            height,
            &readings,
            tenths(),
        );
        let touched = changed(&before, &after, width);
        assert!(!touched.is_empty(), "{width}x{height}");
        let cap = cap_height_for(height, READOUT_CAP_FRACTION);
        let limit = ceil_pixels(cap.mul_add(2.0, cap * LINE_PITCH * 2.0));
        assert!(
            touched.iter().all(|&(_, y)| y <= limit),
            "{width}x{height}: the readout reaches below row {limit}"
        );
    }
}

/// `Ä` and `Привет` draw ink. Fails when the font has no glyph for either and leaves blank
/// cells.
#[test]
fn umlauts_and_cyrillic_letters_draw_ink() {
    let (width, height) = (400_u32, 60_u32);
    for words in ["Ä", "Привет", "Ä1", "Грань", "\u{b0}"] {
        let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
        let run = text.shape(words, 20.0);
        let before = grey(width, height);
        let mut after = before.clone();
        text.draw(
            &mut after,
            (width, height),
            &run,
            (10.0, 40.0),
            [255, 255, 255],
        );
        assert!(
            !changed(&before, &after, width).is_empty(),
            "{words} draws nothing"
        );
    }
}

/// Equal frames have equal bytes, drawn fresh and with warm caches, and a second frame with
/// the same words shapes nothing.
#[test]
fn equal_frames_have_equal_bytes_and_the_second_shapes_nothing() {
    let (width, height) = (640_u32, 360_u32);
    let readings = [MetricReading {
        metric: Metric::Brilliance,
        value: 42.3,
    }];
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    let mut first = grey(width, height);
    draw_overlay(&mut text, &mut first, width, height, &readings, tenths());
    draw_diagnostic_caption(&mut text, &mut first, width, height);
    let shaped = text.shaped_runs();
    assert!(shaped > 0);
    let mut second = grey(width, height);
    draw_overlay(&mut text, &mut second, width, height, &readings, tenths());
    draw_diagnostic_caption(&mut text, &mut second, width, height);
    assert_eq!(first, second);
    assert_eq!(
        text.shaped_runs(),
        shaped,
        "the second frame shapes nothing"
    );
    let mut fresh = grey(width, height);
    let mut other = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    draw_overlay(&mut other, &mut fresh, width, height, &readings, tenths());
    draw_diagnostic_caption(&mut other, &mut fresh, width, height);
    assert_eq!(first, fresh, "a fresh shaper draws the same bytes");
}

#[test]
fn format_reading_matches_each_layouts_own_shape() {
    // 42.3 (not e.g. 42.05) so the expected `{:.1}` rounding is unambiguous
    // regardless of `f32`'s binary rounding of the literal itself.
    for (layout, percentage, angle) in [
        (OverlayLayout::NumbersOnly, "42.3%", "-12.3\u{b0}"),
        (OverlayLayout::ShortLabels, "BRI 42.3%", "ANG -12.3\u{b0}"),
        (
            OverlayLayout::FullLabels,
            "BRILLIANCE 42.3%",
            "TILT ANGLE -12.3\u{b0}",
        ),
    ] {
        assert_eq!(
            format_reading(Metric::Brilliance, 42.3, layout, tenths()),
            percentage
        );
        assert_eq!(
            format_reading(Metric::Angle, -12.3, layout, tenths()),
            angle
        );
    }
}

/// A sweep prints two decimals when an angle of it needs them, else one; the angle carries its
/// sign and unit, and an angle that rounds to zero is plain zero.
#[test]
fn the_angle_on_the_frames_has_its_sign_unit_and_decimals() {
    /// Start, end and step of a sweep, its decimals, and angles with their texts.
    struct Row {
        sweep: (f64, f64, f64),
        decimals: usize,
        angles: &'static [(f64, &'static str)],
    }
    let rows = [
        Row {
            sweep: (-90.0, 90.0, 0.05),
            decimals: 2,
            angles: &[
                (-0.05, "-0.05\u{b0}"),
                (-0.000_001_3, "0.00\u{b0}"),
                (-0.004, "0.00\u{b0}"),
                (-0.006, "-0.01\u{b0}"),
                (-90.0, "-90.00\u{b0}"),
            ],
        },
        Row {
            sweep: (-90.0, 90.0, 0.1),
            decimals: 1,
            angles: &[
                (-0.000_001_3, "0.0\u{b0}"),
                (-0.04, "0.0\u{b0}"),
                (-12.3, "-12.3\u{b0}"),
                (90.0, "90.0\u{b0}"),
            ],
        },
        Row {
            sweep: (-12.5, 25.0, 2.5),
            decimals: 1,
            angles: &[(-12.5, "-12.5\u{b0}")],
        },
        Row {
            sweep: (0.0, 1.0, 0.125),
            decimals: 2,
            angles: &[(0.5, "0.50\u{b0}")],
        },
        Row {
            sweep: (-10.25, 10.0, 1.0),
            decimals: 2,
            angles: &[(-10.25, "-10.25\u{b0}")],
        },
        Row {
            sweep: (0.0, 10.25, 1.0),
            decimals: 2,
            angles: &[(10.25, "10.25\u{b0}")],
        },
        Row {
            sweep: (0.0, 1.0, f64::from(0.1_f32)),
            decimals: 1,
            angles: &[(0.1, "0.1\u{b0}")],
        },
    ];
    for row in rows {
        let (start, end, step) = row.sweep;
        let format = AngleFormat::for_sweep(start, end, step);
        assert_eq!(format.decimals, row.decimals, "{:?}", row.sweep);
        for &(angle, text) in row.angles {
            assert_eq!(format.text(angle), text, "{:?}: {angle}", row.sweep);
        }
    }
}

/// The angles of the poses of a video over `axes` from -1 to 1 degrees, as the frames print
/// them.
fn printed_angles(axes: &[usize], step: f64) -> Vec<String> {
    let format = AngleFormat::for_sweep(-1.0, 1.0, step);
    frame_poses(axes, -1.0, 1.0, step)
        .iter()
        .map(|pose| format.text(f64::from(f64_to_f32(pose.tilt_deg))))
        .collect()
}

/// No two frames in a row of a one-axis pass print one angle, and no frame prints a negative
/// zero.
#[test]
fn neighbouring_frames_never_print_one_angle_twice() {
    for step in [0.01, 0.05, 0.1, 0.125, 1.0] {
        let one = printed_angles(&[0], step);
        assert!(one.len() > 1, "{step}");
        for pair in one.windows(2) {
            assert_ne!(pair[0], pair[1], "{step}");
        }
        for text in one.iter().chain(&printed_angles(&[0, 1], step)) {
            assert!(
                text != "-0.0\u{b0}" && text != "-0.00\u{b0}",
                "{step}: {text}"
            );
        }
    }
}

/// The room a layout takes holds the widest angle as well as the widest percentage, so a
/// planned readout never runs off the frame.
#[test]
fn the_longest_angle_fits_its_row() {
    let angle_of = |layout| match layout {
        OverlayLayout::FullLabels => "TILT ANGLE -90.00\u{b0}",
        OverlayLayout::ShortLabels => "ANG -90.00\u{b0}",
        OverlayLayout::NumbersOnly => "-90.00\u{b0}",
    };
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for (width, height) in [(128_u32, 128_u32), (128, 8192), (1920, 1080)] {
        for count in [1, 5] {
            let plan = plan_overlay(&mut text, width, height, count).expect("a plan");
            let run = text.shape(angle_of(plan.layout), plan.cap);
            let need = 2.0f32.mul_add(row_pad(plan.cap), run.advance);
            assert!(
                need <= (width as f32).mul_add(0.9, 1.0),
                "{width}x{height}, {count}: {need}"
            );
        }
    }
    let cap = 20.0;
    for layout in [
        OverlayLayout::FullLabels,
        OverlayLayout::ShortLabels,
        OverlayLayout::NumbersOnly,
    ] {
        let (need, _) = stacked_extent(&mut text, layout, 1, cap);
        for sample in worst_case_samples(layout) {
            let advance = text.shape(sample, cap).advance;
            assert!(
                need >= 2.0f32.mul_add(row_pad(cap), advance),
                "{layout:?}: {sample}"
            );
        }
    }
}

#[test]
fn metric_color_applies_the_hud_thresholds() {
    assert_eq!(
        metric_color(Metric::Windowing, 5.0),
        metric_color(Metric::Extinction, 5.0)
    );
    assert_ne!(
        metric_color(Metric::Windowing, 5.0),
        metric_color(Metric::Windowing, 20.0)
    );
    assert_ne!(
        metric_color(Metric::Extinction, 5.0),
        metric_color(Metric::Extinction, 20.0)
    );
}

/// The video flags Windowing above 10 percent and Extinction above 9 percent. Each
/// boundary is tested independently, including a reading between the two cutoffs.
#[test]
fn metric_color_flags_above_its_own_limit() {
    let plain = [0x94, 0xA3, 0xB8];
    let ruby = [0xF4, 0x3F, 0x5E];
    let amber = [0xF5, 0x9E, 0x0B];
    for (value, expected) in [
        (10.0_f32.next_down(), plain),
        (10.0, plain),
        (10.0_f32.next_up(), ruby),
    ] {
        assert_eq!(metric_color(Metric::Windowing, value), expected, "{value}");
    }
    for (value, expected) in [
        (9.0_f32.next_down(), plain),
        (9.0, plain),
        (9.0_f32.next_up(), amber),
    ] {
        assert_eq!(metric_color(Metric::Extinction, value), expected, "{value}");
    }
    assert_eq!(metric_color(Metric::Windowing, 9.5), plain);
    assert_eq!(metric_color(Metric::Extinction, 9.5), amber);
    assert_eq!(metric_color(Metric::Windowing, 11.0), ruby);
    assert_eq!(metric_color(Metric::Extinction, 11.0), amber);
}

/// Five readings, one of each metric.
fn five_readings() -> Vec<MetricReading> {
    Metric::ALL
        .into_iter()
        .map(|metric| MetricReading {
            metric,
            value: 100.0,
        })
        .collect()
}

/// The rows are stacked, so ordinary widths keep the full labels for
/// five metrics. Fails when the width is budgeted as if the metrics stood side by side
/// (five times the widest label), which drops them to short labels at 1080p.
#[test]
fn stacked_rows_keep_full_labels_at_ordinary_widths() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    for (w, h) in [(1920_u32, 1080_u32), (3840, 2160), (1080, 1080)] {
        assert_eq!(
            select_overlay_layout(&mut text, w, h, 5),
            OverlayLayout::FullLabels,
            "{w}x{h}"
        );
    }
}

/// Every row of the readout, bar and numbers, lies inside the frame
/// and inside the width budget at extreme portrait and landscape sizes, with the most rows.
/// Fails on capitals sized as a fraction of the height alone (256 px on 128x8192), whose
/// numbers run off the frame.
#[test]
fn the_readout_fits_extreme_frame_sizes() {
    let readings = five_readings();
    for (width, height) in [(128_u32, 8192_u32), (8192, 128), (512, 512), (1920, 1080)] {
        let before = grey(width, height);
        let mut after = before.clone();
        let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
        draw_overlay(&mut text, &mut after, width, height, &readings, tenths());
        let touched = changed(&before, &after, width);
        assert!(!touched.is_empty(), "{width}x{height}: the readout draws");
        assert_eq!(text.skipped_glyphs(), 0, "{width}x{height}");
        let right = touched.iter().map(|&(x, _)| x).max().expect("it draws");
        assert!(
            (right + 1) as f32 <= (width as f32).mul_add(0.9, 1.0),
            "{width}x{height}: the bars reach column {right}"
        );
        let plan = plan_overlay(&mut text, width, height, readings.len()).expect("a plan");
        assert!(plan.cap >= MIN_CAP_HEIGHT_PX, "{width}x{height}");
        let (_, need_h) = stacked_extent(&mut text, plan.layout, readings.len(), plan.cap);
        assert!(need_h <= height as f32, "{width}x{height}: {need_h}");
    }
}

/// On a narrow frame the numbers shrink to fit the width instead of
/// being cut, and the numbers are the content that stays.
#[test]
fn a_narrow_tall_frame_shrinks_the_numbers_instead_of_dropping_them() {
    let mut text = OverlayText::new(ColorSpace::Srgb).expect("the fonts open");
    let plan = plan_overlay(&mut text, 128, 8192, 5).expect("the numbers fit when shrunk");
    assert_eq!(plan.layout, OverlayLayout::NumbersOnly);
    assert!(plan.cap < cap_height_for(8192, READOUT_CAP_FRACTION));
}

#[test]
fn the_readout_has_the_same_color_in_every_space() {
    let emerald = [16, 185, 129];
    assert_eq!(metric_color(Metric::Brilliance, 50.0), emerald);
    let text_of = |space| OverlayText::new(space).expect("the fonts open");
    assert_eq!(text_of(ColorSpace::Srgb).ink(emerald), emerald);
    for (space, expected) in [
        (ColorSpace::DisplayP3, [85_u8, 182, 133]),
        (ColorSpace::Rec2020, [102, 170, 122]),
    ] {
        let ink = text_of(space).ink(emerald);
        for (got, wanted) in ink.into_iter().zip(expected) {
            assert!(got.abs_diff(wanted) <= 1, "{space:?}: {ink:?}");
        }
        assert!(ink[0].abs_diff(emerald[0]) > 50, "{space:?}: {ink:?}");
        let mut back = [ink[0], ink[1], ink[2], 255];
        reencode_rgba8(&mut back, space, ColorSpace::Srgb);
        for (got, wanted) in back.into_iter().zip(emerald) {
            assert!(got.abs_diff(wanted) <= 5, "{space:?}: {back:?}");
        }
    }
    for space in [ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020] {
        let text = text_of(space);
        assert_eq!(text.ink([0, 0, 0]), [0, 0, 0], "{space:?}");
        assert_eq!(text.ink([255, 255, 255]), [255, 255, 255], "{space:?}");
    }
    let drawn = |space| {
        let mut frame = [128, 128, 128, 255].repeat(256 * 256);
        let readings = [MetricReading {
            metric: Metric::Brilliance,
            value: 50.0,
        }];
        draw_overlay(
            &mut text_of(space),
            &mut frame,
            256,
            256,
            &readings,
            tenths(),
        );
        frame
    };
    assert_ne!(drawn(ColorSpace::DisplayP3), drawn(ColorSpace::Srgb));
}

#[test]
fn draw_overlay_does_not_panic_on_a_1px_frame() {
    let mut frame = vec![0u8; 4];
    draw_overlay(
        &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
        &mut frame,
        1,
        1,
        &[MetricReading {
            metric: Metric::Angle,
            value: 0.0,
        }],
        tenths(),
    );
    draw_diagnostic_caption(
        &mut OverlayText::new(ColorSpace::Srgb).expect("the fonts open"),
        &mut frame,
        1,
        1,
    );
}
