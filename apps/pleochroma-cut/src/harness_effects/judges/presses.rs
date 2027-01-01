//! Which control can be pressed and how to judge the result of a press.

/// Finds the first matching control that is enabled and has a reachable center.
#[must_use]
pub(crate) fn first_pressable<T>(
    candidates: impl IntoIterator<Item = T>,
    enabled: impl Fn(&T) -> Option<bool>,
    include: impl Fn(&T) -> bool,
    center: impl Fn(&T) -> Option<(f32, f32)>,
) -> Option<(T, (f32, f32))> {
    candidates
        .into_iter()
        .filter(|element| enabled(element) != Some(false) && include(element))
        .find_map(|element| center(&element).map(|at| (element, at)))
}

/// Finds the center of a positive-size element inside the viewport after applying its popup offset.
#[must_use]
pub(crate) fn visible_center(
    (left, top): (f32, f32),
    (width, height): (f32, f32),
    (view_width, view_height): (f32, f32),
    offset: impl FnOnce((f32, f32)) -> (f32, f32),
) -> Option<(f32, f32)> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let at = (left + width / 2.0, top + height / 2.0);
    let (dx, dy) = offset(at);
    let (x, y) = (at.0 + dx, at.1 + dy);
    (x.is_finite() && y.is_finite() && x >= 0.0 && x <= view_width && y >= 0.0 && y <= view_height)
        .then_some((x, y))
}

/// The head of the cutting table copied as text.
const TABLE_HEAD: &str = "#\tFacet\tAngle";

/// The starts of the sentences of a run that ended without a result.
const UNFINISHED: [&str; 4] = [
    "Optimize failed",
    "Optimize cannot start",
    "Optimize stopped unexpectedly",
    "Optimize cancelled",
];

/// What is wrong with the cutting table copied as text; `rows`: how many steps the design has.
///
/// A concave tier has a tool line of its own, so more lines than steps are right.
#[must_use]
pub fn table_copy_problem(text: &str, rows: usize) -> Option<String> {
    if !text.starts_with(TABLE_HEAD) {
        return Some("the copy does not start with the head of the cutting table".to_owned());
    }
    let lines = text.lines().skip(1).count();
    (lines < rows).then(|| format!("the copy has {lines} line(s) for {rows} step(s)"))
}

/// Whether row `id` stands `by` places further down than before and the others kept their order.
#[must_use]
pub fn row_moved(before: &[i32], after: &[i32], id: i32, by: isize) -> bool {
    let Some(old) = before.iter().position(|&row| row == id) else {
        return false;
    };
    let Some(new) = old.checked_add_signed(by).filter(|&new| new < before.len()) else {
        return false;
    };
    let mut expected = before.to_vec();
    let row = expected.remove(old);
    expected.insert(new, row);
    expected == after
}

/// Why an ended Optimize run is no finished search; `None` for one that found or kept a result.
#[must_use]
pub fn optimize_problem(status: &str) -> Option<String> {
    (status.is_empty() || UNFINISHED.iter().any(|start| status.starts_with(start)))
        .then(|| format!("Optimize ended with {status:?}"))
}

#[cfg(test)]
mod tests {
    use super::{first_pressable, optimize_problem, row_moved, table_copy_problem, visible_center};

    #[derive(Clone, Copy)]
    struct Candidate {
        name: &'static str,
        enabled: Option<bool>,
        include: bool,
        origin: (f32, f32),
        size: (f32, f32),
    }

    const FIRST: Candidate = Candidate {
        name: "first",
        enabled: Some(true),
        include: true,
        origin: (2.0, 4.0),
        size: (8.0, 10.0),
    };

    const SECOND: Candidate = Candidate {
        name: "second",
        origin: (12.0, 14.0),
        ..FIRST
    };

    fn chosen(candidates: &[Candidate]) -> Option<(&str, (f32, f32))> {
        first_pressable(
            candidates.iter().copied(),
            |candidate| candidate.enabled,
            |candidate| candidate.include,
            |candidate| {
                visible_center(candidate.origin, candidate.size, (30.0, 30.0), |_| (0.0, 0.0))
            },
        )
        .map(|(candidate, at)| (candidate.name, at))
    }

    #[test]
    fn only_enabled_candidates_with_a_center_are_pressable_in_drawing_order() {
        let disabled = Candidate {
            enabled: Some(false),
            ..FIRST
        };
        let unspecified = Candidate {
            enabled: None,
            ..FIRST
        };
        assert_eq!(chosen(&[]), None);
        assert_eq!(chosen(&[disabled]), None);
        assert_eq!(chosen(&[disabled, SECOND]), Some(("second", (16.0, 19.0))));
        assert_eq!(chosen(&[unspecified, SECOND]), Some(("first", (6.0, 9.0))));
        assert_eq!(chosen(&[FIRST, SECOND]), Some(("first", (6.0, 9.0))));
        for size in [
            (0.0, 10.0),
            (8.0, 0.0),
            (-1.0, 10.0),
            (8.0, f32::NAN),
            (f32::INFINITY, 10.0),
        ] {
            assert_eq!(chosen(&[Candidate { size, ..FIRST }]), None, "{size:?}");
        }
    }

    #[test]
    fn a_rejected_match_and_a_missing_center_do_not_hide_the_next_control() {
        let excluded = Candidate {
            include: false,
            ..FIRST
        };
        let outside = Candidate {
            origin: (40.0, 40.0),
            ..FIRST
        };
        assert_eq!(chosen(&[excluded]), None);
        assert_eq!(chosen(&[outside]), None);
        assert_eq!(
            chosen(&[excluded, outside, SECOND]),
            Some(("second", (16.0, 19.0))
        ));
        assert_eq!(
            visible_center(outside.origin, outside.size, (30.0, 30.0), |_| (-38.0, -36.0)),
            Some((6.0, 9.0))
        );
    }

    /// The head line of a copied cutting table.
    const HEAD: &str = "#\tFacet\tAngle\tIndex\tNotes\n";
    const NO_HEAD: &str = "the copy does not start with the head of the cutting table";

    /// One move and its answer.
    struct Move {
        before: &'static [i32],
        after: &'static [i32],
        id: i32,
        by: isize,
        moved: bool,
    }

    const fn case(
        before: &'static [i32],
        after: &'static [i32],
        id: i32,
        by: isize,
        moved: bool,
    ) -> Move {
        Move {
            before,
            after,
            id,
            by,
            moved,
        }
    }

    #[test]
    fn a_copied_table_a_moved_row_and_an_ended_run_are_judged() {
        let two = format!("{HEAD}1\tP1\t41\t0\t\n2\tP2\t43\t0\t\n");
        let tool = format!("{two}\tTool: disc\n");
        let one = format!("{HEAD}1\tP1\t41\t0\t\n");
        for (text, rows, answer) in [
            (two.as_str(), 2, None),
            (tool.as_str(), 2, None),
            (one.as_str(), 2, Some("the copy has 1 line(s) for 2 step(s)")),
            (HEAD, 0, None),
            ("Facet: P1, Angle: 41", 1, Some(NO_HEAD)),
            ("", 0, Some(NO_HEAD)),
        ] {
            assert_eq!(table_copy_problem(text, rows).as_deref(), answer, "{text:?}");
        }

        for Move {
            before,
            after,
            id,
            by,
            moved,
        } in [
            case(&[3, 5, 9], &[5, 3, 9], 3, 1, true),
            case(&[5, 3, 9], &[3, 5, 9], 3, -1, true),
            case(&[3, 5, 9], &[3, 5, 9], 3, 1, false),
            case(&[3, 5, 9], &[9, 5, 3], 3, 2, false),
            case(&[3, 5, 9], &[5, 3], 3, 1, false),
            case(&[3, 5, 9], &[3, 5, 9], 7, 1, false),
            case(&[3, 5], &[3, 5], 3, -1, false),
            case(&[3, 5], &[3, 5], 5, 1, false),
        ] {
            assert_eq!(
                row_moved(before, after, id, by),
                moved,
                "{before:?} {after:?} {id} {by}"
            );
        }

        for status in [
            "",
            "Optimize failed: x.",
            "Optimize cannot start: x",
            "Optimize stopped unexpectedly: x.",
            "Optimize cancelled.",
        ] {
            assert_eq!(
                optimize_problem(status),
                Some(format!("Optimize ended with {status:?}"))
            );
        }
        for status in [
            "The best candidate scores no better than the starting stone, so applying it is \
             not recommended. 1 evaluation",
            "Score 1.2 to 1.1",
        ] {
            assert_eq!(optimize_problem(status), None, "{status}");
        }
    }
}
