//! Whether the bar "Where the light goes" shows every share at its place.

/// Where a bar or a segment starts and how wide it is, in logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    /// The left edge.
    pub x: f32,
    /// The width.
    pub width: f32,
}

/// Far below the smallest share of the test (0.04 % of the narrowest bar it accepts, 0.04 px).
const WIDTH_TOLERANCE: f32 = 0.01;
/// For sums of larger numbers.
const PLACE_TOLERANCE: f32 = 0.05;

/// What is wrong with the segments of `bar`, as (check, text).
///
/// `parts` holds the name, the place (`None`: not found) and the share of each, left to right.
#[must_use]
pub fn bar_problems(
    bar: Span,
    parts: &[(&str, Option<Span>, f32)],
) -> Vec<(&'static str, String)> {
    let width = bar.width;
    if width <= 100.0 {
        return vec![(
            "light-bar",
            format!("the bar is {width} px wide, too narrow to judge"),
        )];
    }
    let missing: Vec<_> = parts
        .iter()
        .filter(|(_, place, _)| place.is_none())
        .map(|(name, _, _)| {
            (
                "light-bar-part",
                format!("the bar has no segment {name}"),
            )
        })
        .collect();
    if !missing.is_empty() {
        return missing;
    }
    let total: f32 = parts.iter().map(|(_, _, share)| share).sum();
    let mut found = Vec::new();
    let mut filled = 0.0;
    for &(name, place, share) in parts {
        let Some(place) = place else {
            continue;
        };
        let wanted = width * share / total;
        if (place.width - wanted).abs() > WIDTH_TOLERANCE {
            found.push((
                "light-bar-part",
                format!(
                    "{name} is {} px wide, wanted {wanted} of {width}",
                    place.width
                ),
            ));
        }
        let end = bar.x + filled;
        if (place.x - end).abs() > PLACE_TOLERANCE {
            found.push((
                "light-bar-part",
                format!(
                    "{name} starts at {}, the segment before it ends at {end}",
                    place.x
                ),
            ));
        }
        filled += place.width;
    }
    if (filled - width).abs() > PLACE_TOLERANCE {
        found.push((
            "light-bar-filled",
            format!("the segments fill {filled} px of {width}"),
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARES: [f32; 6] = [40.0, 5.0, 20.0, 34.9, 0.04, 0.06];
    const NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

    type Parts = Vec<(&'static str, Option<Span>, f32)>;

    fn laid_out(width: f32) -> Parts {
        let mut x = 900.0;
        NAMES
            .into_iter()
            .zip(SHARES)
            .map(|(name, share)| {
                let part = Span {
                    x,
                    width: width * share / 100.0,
                };
                x += part.width;
                (name, Some(part), share)
            })
            .collect()
    }

    fn judged(width: f32, parts: &Parts) -> Vec<(&'static str, String)> {
        bar_problems(Span { x: 900.0, width }, parts)
    }

    fn checks(found: &[(&'static str, String)]) -> Vec<&'static str> {
        found.iter().map(|(check, _)| *check).collect()
    }

    fn emptied(part: &mut (&'static str, Option<Span>, f32)) {
        if let Some(span) = part.1.as_mut() {
            span.width = 0.0;
        }
    }

    #[test]
    fn a_missing_or_empty_tiny_segment_is_named() {
        let right = laid_out(220.0);
        assert_eq!(judged(220.0, &right), [] as [(&str, String); 0]);

        let mut one = right.clone();
        one[4].1 = None;
        assert_eq!(
            judged(220.0, &one),
            [("light-bar-part", "the bar has no segment e".to_owned())]
        );

        let mut two = one;
        two[5].1 = None;
        assert_eq!(
            judged(220.0, &two),
            [
                ("light-bar-part", "the bar has no segment e".to_owned()),
                ("light-bar-part", "the bar has no segment f".to_owned()),
            ]
        );

        let mut empty = right.clone();
        emptied(&mut empty[5]);
        let found = judged(220.0, &empty);
        assert_eq!(checks(&found), ["light-bar-part", "light-bar-filled"]);
        assert!(found[0].1.starts_with("f is 0 px wide"), "{found:?}");

        let mut hidden = right.clone();
        emptied(&mut hidden[4]);
        emptied(&mut hidden[5]);
        // The sixth starts where the fifth was laid out, the fifth is now empty before it.
        if let Some(span) = hidden[5].1.as_mut() {
            span.x = right[4].1.map_or(0.0, |part| part.x);
        }
        assert_eq!(
            checks(&judged(220.0, &hidden)),
            ["light-bar-part", "light-bar-part", "light-bar-filled"]
        );

        let mut moved = right;
        if let Some(span) = moved[2].1.as_mut() {
            span.x += 1.0;
        }
        let found = judged(220.0, &moved);
        assert_eq!(checks(&found), ["light-bar-part"]);
        assert!(found[0].1.starts_with("c starts at 1000"), "{found:?}");

        assert_eq!(
            judged(100.0, &laid_out(100.0)),
            [(
                "light-bar",
                "the bar is 100 px wide, too narrow to judge".to_owned()
            )]
        );
        assert_eq!(
            judged(100.5, &laid_out(100.5)),
            [] as [(&str, String); 0]
        );
    }
}
