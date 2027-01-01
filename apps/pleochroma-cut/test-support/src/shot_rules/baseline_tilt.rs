//! The measured Tilt group of the Baseline figures card.

use super::{Rect, caption_range, valid_shot_rect};

const NAMES: [&str; 3] = ["Tilt Brilliance", "Tilt Windowing", "Tilt Extinction"];

/// The labels the card must actually show, based on the three measured model rows.
///
/// # Errors
///
/// A measurement is absent, invalid or filed under the wrong row.
pub fn measured_labels(rows: &[(&str, &str)]) -> Result<[String; 3], String> {
    let rows: [(&str, &str); 3] = rows
        .try_into()
        .map_err(|_| format!("the Baseline model has {} tilt rows, expected three", rows.len()))?;
    let mut labels = NAMES.map(str::to_owned);
    for ((name, value), expected) in rows.into_iter().zip(&mut labels) {
        if name != expected.as_str() {
            return Err(format!("the Baseline model has {name:?}, expected {expected:?}"));
        }
        let measured = value
            .strip_suffix(" %")
            .and_then(|value| value.parse::<f32>().ok())
            .is_some_and(|value| (0.0..=100.0).contains(&value));
        if !measured {
            return Err(format!("{name} has no measured percentage: {value:?}"));
        }
        expected.push(' ');
        expected.push_str(value);
    }
    Ok(labels)
}

fn within_body(clip: Rect, label: &str, part: Rect) -> Result<(), String> {
    if !valid_shot_rect(part) {
        return Err(format!("{label} has invalid bounds {part:?}"));
    }
    if part.x < clip.x || part.y < clip.y || part.right() > clip.right() || part.bottom() > clip.bottom()
    {
        return Err(format!("{label} {part:?} is clipped by the Baseline body {clip:?}"));
    }
    Ok(())
}

/// Rejects a missing, clipped, mismatched or out-of-order tilt group in the open card.
///
/// # Errors
///
/// The caption, range, measured values, order or clip does not match the capture.
pub fn group_shown(
    range: &str,
    caption: Option<(&str, Rect)>,
    rows: &[(String, Rect)],
    expected: &[String; 3],
    clip: Rect,
) -> Result<(), String> {
    if !valid_shot_rect(clip) {
        return Err(format!("the Baseline body has invalid bounds {clip:?}"));
    }
    let (text, title) = caption.ok_or_else(|| {
        format!("the Tilt average caption is clipped or missing from the open Baseline body {clip:?}")
    })?;
    caption_range(text, range)?;
    within_body(clip, text, title)?;
    if rows.len() != expected.len() {
        return Err(format!(
            "the open Baseline body {clip:?} shows {} of three tilt rows: {rows:?}",
            rows.len()
        ));
    }
    let mut previous = title;
    for ((label, bounds), expected) in rows.iter().zip(expected) {
        let reading = label.split_once(", change ").map_or(label.as_str(), |(reading, _)| reading);
        if reading != expected {
            return Err(format!("the Baseline row reads {label:?}, expected {expected:?}"));
        }
        within_body(clip, expected, *bounds)?;
        if previous.bottom() > bounds.y {
            return Err(format!("{expected} is above or overlaps its predecessor"));
        }
        previous = *bounds;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Rect, group_shown, measured_labels};

    const RANGE: &str = "to \u{b1}90\u{b0}";
    const CAPTION: &str = "Tilt average to \u{b1}90\u{b0}";

    const fn row(y: f32, h: f32) -> Rect {
        Rect { x: 10.0, y, w: 240.0, h }
    }

    fn labels() -> [String; 3] {
        measured_labels(&[
            ("Tilt Brilliance", "47.1 %"),
            ("Tilt Windowing", "0.0 %"),
            ("Tilt Extinction", "35.2 %"),
        ])
        .expect("measured rows including zero")
    }

    #[test]
    fn model_labels_require_the_three_measured_rows() {
        assert_eq!(labels()[1], "Tilt Windowing 0.0 %");
        let bad = |name, value| {
            measured_labels(&[
                ("Tilt Brilliance", "47.1 %"),
                (name, value),
                ("Tilt Extinction", "35.2 %"),
            ])
        };
        assert!(measured_labels(&[]).is_err());
        assert!(bad("Windowing", "0.0 %").is_err());
        for value in ["", "not measured", "—", "6.0", "NaN %", "101.0 %"] {
            assert!(bad("Tilt Windowing", value).is_err(), "{value}");
        }
    }

    #[test]
    fn only_a_whole_measured_group_fits_the_open_baseline_body() {
        let expected = labels();
        let clip = row(100.0, 84.0);
        let caption = Some((CAPTION, row(100.0, 15.0)));
        let mut rows = [
            (format!("{}, change 0.0", expected[0]), row(115.0, 20.0)),
            (expected[1].clone(), row(138.0, 20.0)),
            (expected[2].clone(), row(164.0, 20.0)),
        ];
        let check = |caption, rows: &[(String, Rect)]| {
            group_shown(RANGE, caption, rows, &expected, clip)
        };
        assert!(check(caption, &rows).is_ok());
        assert!(check(None, &rows).is_err());
        assert!(check(Some((CAPTION, row(99.75, 15.0))), &rows).is_err());
        assert!(check(Some(("Tilt average to \u{b1}30\u{b0}", row(100.0, 15.0))), &rows).is_err());
        assert!(check(caption, &rows[..2]).is_err());
        assert!(check(caption, &[rows[0].clone(), rows[1].clone(), rows[1].clone()]).is_err());
        rows.swap(1, 2);
        assert!(check(caption, &rows).is_err());
        rows.swap(1, 2);
        rows[2].0 = "Tilt Extinction, not measured".to_owned();
        assert!(check(caption, &rows).is_err());
        rows[2].0 = "Tilt Extinction 35.1 %".to_owned();
        assert!(check(caption, &rows).is_err());
        rows[2].0.clone_from(&expected[2]);
        rows[2].1 = row(164.25, 20.0);
        assert!(check(caption, &rows).is_err());
        rows[2].1 = row(164.0, 0.0);
        assert!(check(caption, &rows).is_err());
        rows[2].1 = row(f32::NAN, 20.0);
        assert!(check(caption, &rows).is_err());
    }
}
