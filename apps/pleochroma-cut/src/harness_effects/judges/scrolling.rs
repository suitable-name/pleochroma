//! Walking a list in small steps until a row comes into view.

/// A list that shows a part of its rows.
pub trait Scrolled {
    /// The wanted row is on screen.
    fn shows(&self) -> bool;

    /// Turns the wheel by `delta` px (negative moves towards the end).
    /// Returns false when the list is unavailable.
    fn turn(&mut self, delta: f32) -> bool;
}

/// Goes from the top to the end in steps of 100 px until the wanted row shows,
/// then half a step further.
pub fn walk_to(list: &mut dyn Scrolled) -> bool {
    if list.shows() {
        return true;
    }
    if !list.turn(100_000.0) {
        return false;
    }
    for _ in 0..120 {
        if list.shows() {
            return list.turn(-50.0) && (list.shows() || list.turn(50.0) && list.shows());
        }
        if !list.turn(-100.0) {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rows {
        content: f32,
        view: f32,
        at: f32,
        row: Option<(f32, f32)>,
        there: bool,
        turns: u32,
    }

    impl Scrolled for Rows {
        fn shows(&self) -> bool {
            self.row.is_some_and(|(top, bottom)| top < self.at + self.view && bottom > self.at)
        }

        fn turn(&mut self, delta: f32) -> bool {
            self.turns += 1;
            self.at = (self.at - delta).clamp(0.0, self.content - self.view);
            self.there
        }
    }

    #[test]
    fn a_walk_finds_the_row_in_the_middle_and_says_when_there_is_none() {
        for (view, at, row, there, found, expected_at, turns) in [
            (600.0, 1400.0, Some((900.0, 930.0)), true, true, 450.0, 6),
            (600.0, 700.0, Some((900.0, 930.0)), true, true, 700.0, 0),
            (40.0, 1960.0, Some((130.0, 150.0)), true, true, 100.0, 4),
            (600.0, 1400.0, None, true, false, 1400.0, 121),
            (600.0, 1400.0, Some((900.0, 930.0)), false, false, 0.0, 1),
        ] {
            let mut list = Rows { content: 2000.0, view, at, row, there, turns: 0 };
            assert_eq!(walk_to(&mut list), found);
            assert!((list.at - expected_at).abs() < f32::EPSILON);
            assert_eq!(list.turns, turns);
        }
    }
}
