use pleochroma::color::metrics::{AxisExtras, AxisProfile, TiltToWindow};
use slint::Model;

use super::{EXTRA_COLUMNS, STROKES, SweepExtras, path_of, shown};
use crate::{TiltExtraCurve, TiltExtraCurves, TiltToWindowState};

/// Extras whose curve number `column` (0 to 15, the order of the copied table) holds
/// `value(column, offset)` at tilt index `offset`.
pub(in crate::gui::tilt) fn extras_from(value: impl Fn(usize, usize) -> f32) -> AxisExtras {
    let curve =
        |column: usize| -> [f32; 181] { std::array::from_fn(|offset| value(column, offset)) };
    AxisExtras {
        glare_pct: curve(0),
        head_shadow_pct: curve(1),
        leak_pct: curve(2),
        dark_sky_pct: curve(3),
        unresolved_pct: curve(4),
        open_brilliance_pct: curve(5),
        other_brilliance_pct: curve(6),
        other_windowing_pct: curve(7),
        other_extinction_pct: curve(8),
        even_brightness_pct: curve(9),
        fading_brightness_pct: curve(10),
        table_brilliance_pct: curve(11),
        table_windowing_pct: curve(12),
        table_head_shadow_pct: curve(13),
        even_table_brightness_pct: curve(14),
        fading_table_brightness_pct: curve(15),
    }
}

/// A number that names its column, axis and tilt index; no two of them share one.
pub(in crate::gui::tilt) fn marker(column: usize, axis: usize, offset: usize) -> f32 {
    f32::from(u16::try_from(column * 1000 + axis * 200 + offset).expect("fits"))
}

/// The fields of the model, each with the number of its column of the copied table.
fn fields(curves: &TiltExtraCurves) -> [(usize, &TiltExtraCurve); 12] {
    [
        (1, &curves.head_shadow),
        (5, &curves.open_brilliance),
        (6, &curves.other_brilliance),
        (7, &curves.other_windowing),
        (8, &curves.other_extinction),
        (9, &curves.even_brightness),
        (10, &curves.fading_brightness),
        (11, &curves.table_brilliance),
        (12, &curves.table_windowing),
        (13, &curves.table_head_shadow),
        (14, &curves.even_table_brightness),
        (15, &curves.fading_table_brightness),
    ]
}

fn held(value: impl Fn(usize, usize, usize) -> f32, onset: TiltToWindow) -> SweepExtras {
    let axes = (0..4)
        .map(|axis| extras_from(|column, offset| value(column, axis, offset)))
        .collect();
    SweepExtras::new(axes, onset)
}

/// The strings are cut when the extras are made, and publishing only wraps them.
#[test]
fn the_curves_are_drawn_once_per_sweep() {
    STROKES.set(0);
    let extras = SweepExtras::of(&sweep()).expect("a whole sweep");
    // 12 curves by 4 axes.
    assert_eq!(STROKES.get(), 48);
    let _ = shown(Some(&extras));
    let _ = shown(Some(&extras));
    let _ = shown(None);
    assert_eq!(STROKES.get(), 48);
    assert_eq!(extras.drawn.len(), 16);
}

/// The columns of the copied table alone reach no field of the model and no stroke is cut for
/// them.
#[test]
fn a_column_of_the_table_alone_is_no_curve_of_the_chart() {
    let table_only: Vec<&str> = EXTRA_COLUMNS
        .iter()
        .filter(|column| column.slot.is_none())
        .map(|column| column.header)
        .collect();
    assert_eq!(
        table_only,
        ["Glare (%)", "Leak (%)", "Dark Sky (%)", "Unresolved (%)"]
    );

    let extras = held(marker, TiltToWindow::Never);
    let strokes: Vec<usize> = extras.drawn.iter().map(Vec::len).collect();
    assert_eq!(strokes, [0, 4, 0, 0, 0, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4]);

    STROKES.set(0);
    let _ = SweepExtras::of(&sweep()).expect("a whole sweep");
    assert_eq!(STROKES.get(), 48);
}

/// Fails when a field of the model holds another curve, axis or tilt than its own, in its
/// values or in its path.
#[test]
fn each_model_field_holds_its_own_curve() {
    let marked = shown(Some(&held(marker, TiltToWindow::Never))).curves;
    for (column, field) in fields(&marked) {
        assert_eq!(field.values.row_count(), 4);
        for axis in 0..4 {
            let row = field.values.row_data(axis).expect("four axes");
            assert_eq!(row.row_count(), 181);
            for offset in 0..181 {
                assert_eq!(row.row_data(offset), Some(marker(column, axis, offset)));
            }
        }
    }
    // Flat curves below 100 %, a height for each curve and axis: the path starts at the left
    // edge at y = 100 - value.
    let height =
        |column: usize, axis: usize| f32::from(u16::try_from(column * 5 + axis).expect("fits"));
    let flat = held(
        |column, axis, _| height(column, axis),
        TiltToWindow::Never,
    );
    for (column, extra) in EXTRA_COLUMNS.iter().enumerate() {
        for axis in 0..4 {
            let path = path_of(extra, &flat.axes()[axis]);
            let start = format!("M 0.00 {:.2} ", 100.0 - height(column, axis));
            assert!(path.starts_with(&start), "{column} {axis}: {path}");
        }
    }
}

/// A table curve's path breaks at a tilt without a reading, and a measured zero is drawn.
/// The value stays -1 in the model.
#[test]
fn a_table_path_has_a_gap_without_a_reading_and_keeps_a_zero() {
    let extras = held(
        |column, _, offset| match (column, offset) {
            (11, 5) => -1.0,
            (11, 6) => 0.0,
            _ => 50.0,
        },
        TiltToWindow::Never,
    );
    let curves = shown(Some(&extras)).curves;
    let path = path_of(&EXTRA_COLUMNS[11], &extras.axes()[0]);
    // Tilt index i lies at x = i * 100 / 180.
    assert!(!path.contains(" 2.78 "), "the gap is not drawn: {path}");
    assert!(path.contains("L 2.22 50.00 M 3.33 100.00"), "{path}");
    let row = curves.table_brilliance.values.row_data(0).expect("a row");
    assert_eq!(row.row_data(5), Some(-1.0));
    assert_eq!(row.row_data(6), Some(0.0));
    // Control: a curve without a gap is one line.
    let whole = path_of(&EXTRA_COLUMNS[0], &extras.axes()[0]);
    assert_eq!(whole.matches('M').count(), 1);
}

/// Each curve's stroke is its path cut into its own line style, and the model names that
/// style. Fails when a curve is drawn in another's style, a solid curve is cut, a dashed or
/// dotted one is not, or a gap is bridged.
#[test]
fn each_stroke_is_its_path_in_its_own_line_style() {
    let extras = held(|_, _, _| 50.0, TiltToWindow::Never);
    let curves = shown(Some(&extras)).curves;
    let styles: Vec<i32> = fields(&curves)
        .into_iter()
        .map(|(_, field)| field.dash)
        .collect();
    // Solid 0, walk-around 1, no head 2, even dome 3, fading dome 4, table 5, in the order of
    // the copied table.
    assert_eq!(styles, [0, 2, 1, 1, 1, 3, 4, 5, 5, 5, 5, 5]);
    // A flat line at 50 % across a chart 860 px wide: one viewbox unit is 8.6 px, and the path
    // has a point every 0.56 units. So a dash of d px ends at x = d / 8.6 and the next one
    // starts at (d + gap) / 8.6: 6 + 4 (dashed), 14 + 5 (long), 10 + 10 (wide), 3 + 3
    // (short) and 1 + 5 (dotted). A point inside a dash is written as it is passed.
    for (column, field) in fields(&curves) {
        let path = path_of(&EXTRA_COLUMNS[column], &extras.axes()[0]);
        let stroke = field.strokes.row_data(0).expect("a stroke");
        assert_eq!(field.strokes.row_count(), 4);
        let start = match field.dash {
            0 => {
                assert_eq!(stroke.as_str(), path, "{column}");
                continue;
            }
            1 => "M 0.00 50.00 L 0.56 50.00 L 0.70 50.00 M 1.16 50.00 ",
            2 => "M 0.00 50.00 L 0.56 50.00 L 1.11 50.00 L 1.63 50.00 M 2.21 50.00 ",
            3 => "M 0.00 50.00 L 0.56 50.00 L 1.11 50.00 L 1.16 50.00 M 2.33 50.00 ",
            4 => "M 0.00 50.00 L 0.35 50.00 M 0.70 50.00 ",
            _ => "M 0.00 50.00 L 0.12 50.00 M 0.70 50.00 ",
        };
        assert!(stroke.starts_with(start), "{column}: {stroke}");
    }
    // A tilt without a reading stays a gap in the cut line: nothing is drawn from x = 2.22
    // (index 4) to x = 3.33 (index 6).
    let holed = shown(Some(&held(
        |column, _, offset| {
            if (column, offset) == (11, 5) {
                -1.0
            } else {
                50.0
            }
        },
        TiltToWindow::Never,
    )))
    .curves;
    let stroke = holed
        .table_brilliance
        .strokes
        .row_data(0)
        .expect("a stroke");
    assert!(!stroke.contains(" 2.78 "), "{stroke}");
}

/// The three states of the tilt to window stay apart, a crossing at 90 is not "never",
/// and replacing the extras leaves nothing of the older ones.
#[test]
fn a_replaced_sweep_leaves_nothing_of_the_older_one() {
    let first = held(marker, TiltToWindow::Crossed(90.0));
    let full = shown(Some(&first));
    assert_eq!(full.state, TiltToWindowState::Crossed);
    assert_eq!(full.degrees.to_bits(), 90.0_f32.to_bits());

    let none = shown(None);
    assert_eq!(none.state, TiltToWindowState::Unavailable);
    assert_eq!(none.degrees.to_bits(), 0.0_f32.to_bits());
    for (_, field) in fields(&none.curves) {
        assert_eq!((field.values.row_count(), field.strokes.row_count()), (0, 0));
    }

    let again = shown(Some(&held(|_, _, _| 7.0, TiltToWindow::Never)));
    assert_eq!(again.state, TiltToWindowState::Never);
    assert_eq!(again.degrees.to_bits(), 0.0_f32.to_bits());
    for (_, field) in fields(&again.curves) {
        let row = field.values.row_data(3).expect("four axes");
        assert!(row.iter().all(|value| value.to_bits() == 7.0_f32.to_bits()));
    }
}

/// Four measured axes whose windowing rises from 8 % at 36 degrees to 12 % at 37 degrees on the
/// positive half of the third axis and is zero elsewhere.
fn sweep() -> Vec<AxisProfile> {
    (0..4)
        .map(|axis| {
            let windowing = std::array::from_fn(|offset| match (axis, offset) {
                (2, 126) => 8.0,
                (2, 127) => 12.0,
                _ => 0.0,
            });
            AxisProfile {
                brilliance: [50.0; 181],
                extinction: [0.0; 181],
                windowing,
                measured: true,
                extras: Some(Box::new(extras_from(|column, offset| {
                    marker(column, axis, offset)
                }))),
            }
        })
        .collect()
}

/// A sweep without extras, of fewer axes or with an unmeasured axis has
/// neither extras nor a tilt to window.
#[test]
fn only_a_whole_sweep_with_extras_has_extras_and_a_tilt_to_window() {
    let whole = SweepExtras::of(&sweep()).expect("control: a whole sweep");
    assert_eq!(whole.axes().len(), 4);
    for (axis, extras) in whole.axes().iter().enumerate() {
        assert_eq!(extras.glare_pct[3].to_bits(), marker(0, axis, 3).to_bits());
    }
    // 10 % lies halfway between 8 % at 36 degrees (index 126) and 12 % at 37 degrees.
    assert_eq!(whole.onset, TiltToWindow::Crossed(36.5));

    let mut without = sweep();
    without[1].extras = None;
    assert!(
        SweepExtras::of(&without).is_none(),
        "one axis without extras"
    );
    assert!(SweepExtras::of(&sweep()[..3]).is_none(), "three axes");
    let mut unmeasured = sweep();
    unmeasured[3].measured = false;
    assert!(SweepExtras::of(&unmeasured).is_none(), "an unmeasured axis");
}
