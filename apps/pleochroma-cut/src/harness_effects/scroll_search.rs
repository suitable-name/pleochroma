//! When a control counts as in view, and which way the wheel turns to bring it there.

use super::screen::Rect;

/// How many wheel turns a control is looked for with.
pub const TURNS: u32 = 64;
/// A turn that takes any scroll area back to its top.
const TO_TOP: f32 = 10_000.0;
/// How far one turn moves at most, in Slint's wheel units.
const STEP: f32 = 120.0;

/// Whether `seen` is in view in `clip`.
///
/// Its middle lies between the left and the right edge. A control no higher than the area lies
/// inside it from top to bottom, with a pixel of slack; a higher one needs its middle there.
#[must_use]
pub const fn in_view(clip: Rect, seen: Rect) -> bool {
    let (x, _) = seen.center();
    x >= clip.x && x <= clip.x + clip.w && stands_in(clip, seen)
}

/// The part of [`in_view`] a vertical turn can change.
const fn stands_in(clip: Rect, seen: Rect) -> bool {
    if seen.h <= clip.h {
        seen.y >= clip.y - 1.0 && seen.y + seen.h <= clip.y + clip.h + 1.0
    } else {
        let (_, middle) = seen.center();
        middle >= clip.y && middle <= clip.y + clip.h
    }
}

/// The turns of one search.
#[derive(Debug, Default)]
pub struct Search {
    turns: u32,
    to_top: u32,
}

impl Search {
    /// The next turn of the wheel (positive: towards the top) after a look that saw the
    /// control at `seen`, not in view, or not at all; `None` when it is given up.
    pub const fn turn(&mut self, clip: Rect, seen: Option<Rect>) -> Option<f32> {
        if self.turns >= TURNS {
            return None;
        }
        // At most half the area, so that no turn jumps over the control.
        let step = STEP.min(clip.h / 2.0);
        let delta = match seen {
            None if self.to_top < 2 => {
                self.to_top += 1;
                TO_TOP
            }
            None => -step,
            // Only beside the area: a vertical turn cannot help.
            Some(seen) if stands_in(clip, seen) => return None,
            Some(seen) => {
                let (above, below) = if seen.h <= clip.h {
                    (clip.y - seen.y, seen.y + seen.h - clip.y - clip.h)
                } else {
                    let apart = clip.center().1 - seen.center().1;
                    (apart, -apart)
                };
                if above > 0.0 {
                    step.min(above)
                } else {
                    -step.min(below)
                }
            }
        };
        self.turns += 1;
        Some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, Search, in_view};

    /// Looks for a control at `y` of a list of height `content` that shows `clip_h` of it from
    /// `offset` on; whether it came into view, and after how many turns.
    fn search(clip_h: f32, content: f32, mut offset: f32, y: f32, h: f32) -> (bool, u32) {
        let clip = Rect {
            x: 0.0,
            y: 0.0,
            w: 300.0,
            h: clip_h,
        };
        let mut search = Search::default();
        let mut turns = 0;
        loop {
            let top = y - offset;
            let seen = (top < clip_h && top + h > 0.0).then_some(Rect {
                x: 0.0,
                y: top,
                w: 300.0,
                h,
            });
            if seen.is_some_and(|seen| in_view(clip, seen)) {
                return (true, turns);
            }
            let Some(delta) = search.turn(clip, seen) else {
                return (false, turns);
            };
            offset = (offset - delta).clamp(0.0, content - clip_h);
            turns += 1;
        }
    }

    #[test]
    fn a_control_that_arrives_on_the_last_turn_is_found() {
        assert_eq!(search(240.0, 20000.0, 0.0, 7600.0, 20.0), (true, 64));
        assert_eq!(search(240.0, 20000.0, 0.0, 7720.0, 20.0), (false, 64));
    }

    #[test]
    fn a_control_above_the_view_is_found() {
        assert_eq!(search(240.0, 2000.0, 1760.0, 0.0, 20.0), (true, 1));
        assert_eq!(search(240.0, 2000.0, 1760.0, 1500.0, 20.0), (true, 13));
        let clip = Rect {
            x: 0.0,
            y: 0.0,
            w: 300.0,
            h: 240.0,
        };
        let mut fresh = Search::default();
        let turns = [
            fresh.turn(clip, None),
            fresh.turn(clip, None),
            fresh.turn(clip, None),
        ];
        assert_eq!(turns, [Some(10000.0), Some(10000.0), Some(-120.0)]);
    }

    #[test]
    fn no_list_jumps_over_the_control() {
        for (clip_h, row, rows) in [
            (150.0_f32, 30.0_f32, 30_u16),
            (150.0, 100.0, 12),
            (60.0, 58.0, 20),
            (100.0, 400.0, 5),
            (40.0, 40.0, 20),
        ] {
            let content = row * f32::from(rows);
            let end = content - clip_h;
            for from in [0.0, end / 2.0, end] {
                for index in 0..rows {
                    let y = row * f32::from(index);
                    let (found, turns) = search(clip_h, content, from, y, row);
                    assert!(
                        found && turns <= 64,
                        "{clip_h}, {row}, {rows}: row {index} from {from}: {turns} turns"
                    );
                }
            }
        }
    }

    #[test]
    fn a_half_hidden_control_is_not_in_view() {
        let clip = Rect {
            x: 10.0,
            y: 100.0,
            w: 200.0,
            h: 240.0,
        };
        for (x, y, w, h, seen_whole, turn) in [
            (20.0, 100.0, 50.0, 30.0, true, None),
            (20.0, 99.0, 50.0, 30.0, true, None),
            (20.0, 98.5, 50.0, 30.0, false, Some(1.5)),
            (20.0, 60.0, 50.0, 30.0, false, Some(40.0)),
            (20.0, 325.0, 50.0, 30.0, false, Some(-15.0)),
            (20.0, 400.0, 50.0, 30.0, false, Some(-90.0)),
            (20.0, 0.0, 50.0, 440.0, true, None),
            (20.0, 130.0, 50.0, 500.0, false, Some(-120.0)),
            (300.0, 150.0, 50.0, 30.0, false, None),
        ] {
            let seen = Rect { x, y, w, h };
            assert_eq!(in_view(clip, seen), seen_whole, "{seen:?}");
            if !seen_whole {
                assert_eq!(Search::default().turn(clip, Some(seen)), turn, "{seen:?}");
            }
        }
    }
}
