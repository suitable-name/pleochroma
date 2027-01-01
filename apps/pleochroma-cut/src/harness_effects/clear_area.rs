//! Where a picture under cards and chips is free for the pointer, and which part of a scroll
//! area is.

use super::screen::Rect;

/// How far from the middle of the picture a middle of a drag is tried, in logical pixels.
const SHIFTS: [f32; 7] = [0.0, 70.0, -70.0, 140.0, -140.0, 210.0, -210.0];
/// How far both ends of a drag keep from the edge of the picture.
const EDGE: f32 = 8.0;
/// The distance between two points of a path that are looked at. No blocked rectangle is
/// narrower than 14 px, so none fits between two of them.
const SPACING: f32 = 4.0;
/// Room kept clear on all four sides of a scroll area.
const INSET: f32 = 2.0;

/// What of a drag has to be free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Free {
    /// Every point from the press to the release.
    Path,
    /// The press only.
    Start,
}

/// The start of a drag of `by` in `area` that is free of `blocked`, nearest the middle.
#[must_use]
pub fn clear_drag(
    area: Rect,
    blocked: &[Rect],
    by: (f32, f32),
    free: Free,
) -> Option<(f32, f32)> {
    let (cx, cy) = area.center();
    let mut middles: Vec<(f32, f32)> = SHIFTS
        .iter()
        .flat_map(|&x| SHIFTS.iter().map(move |&y| (cx + x, cy + y)))
        .collect();
    let far = |point: &(f32, f32)| (point.0 - cx).hypot(point.1 - cy);
    // Stable, so equally near middles keep the order of the shifts.
    middles.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let inside = |(x, y): (f32, f32)| {
        x >= area.x + EDGE
            && x <= area.x + area.w - EDGE
            && y >= area.y + EDGE
            && y <= area.y + area.h - EDGE
    };
    let taken = |point: (f32, f32)| blocked.iter().any(|rect| rect.contains(point));
    let (dx, dy) = by;
    let steps = (dx.hypot(dy) / SPACING).ceil().max(1.0);
    middles
        .into_iter()
        .map(|(x, y)| (dx.mul_add(-0.5, x), dy.mul_add(-0.5, y)))
        .find(|&start| {
            let end = (start.0 + dx, start.1 + dy);
            inside(start)
                && inside(end)
                && match free {
                    Free::Start => !taken(start),
                    Free::Path => (0..=u16::MAX)
                        .map(f32::from)
                        .take_while(|&i| i <= steps)
                        .all(|i| {
                            let share = i / steps;
                            !taken((dx.mul_add(share, start.0), dy.mul_add(share, start.1)))
                        }),
                }
        })
}

/// The overlays of `area` among `found`, each with the room to keep around it.
///
/// A rectangle of half the area or more is a layer over everything and says nothing.
#[must_use]
pub fn overlays(area: Rect, found: &[(Rect, f32)]) -> Vec<Rect> {
    found
        .iter()
        .map(|(rect, pad)| rect.grown(*pad))
        .filter(|rect| rect.w * rect.h < area.w * area.h * 0.5)
        .collect()
}

/// Room kept for a scroll bar that is not in the tree: the 14 px Fluent bar and 2 px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRoom {
    /// Room at the right for an upright bar.
    pub side: f32,
    /// Room at the bottom for a sideways bar.
    pub bottom: f32,
}

impl BarRoom {
    /// No room: only the bars in the tree count.
    pub const NONE: Self = Self {
        side: 0.0,
        bottom: 0.0,
    };
}

/// The part of `area` clear of its scroll `bars`; `None` when it is not finite or under
/// 24 x 16 px.
#[must_use]
pub fn clear_of_bars(area: Rect, bars: &[Rect], missing: BarRoom) -> Option<Rect> {
    let mut left = area.x;
    let mut right = area.x + area.w;
    let mut top = area.y;
    let mut bottom = area.y + area.h;
    let mut vertical_found = false;
    let mut horizontal_found = false;
    let overlapping = bars.iter().filter(|bar| {
        bar.w > 0.0
            && bar.h > 0.0
            && bar.x < area.x + area.w
            && bar.x + bar.w > area.x
            && bar.y < area.y + area.h
            && bar.y + bar.h > area.y
    });
    for bar in overlapping {
        if bar.h > bar.w {
            vertical_found = true;
            if bar.center().0 >= area.center().0 {
                right = right.min(bar.x - INSET);
            } else {
                left = left.max(bar.x + bar.w + INSET);
            }
        } else if bar.w > bar.h {
            horizontal_found = true;
            if bar.center().1 >= area.center().1 {
                bottom = bottom.min(bar.y - INSET);
            } else {
                top = top.max(bar.y + bar.h + INSET);
            }
        }
    }
    if !vertical_found {
        right -= missing.side;
    }
    if !horizontal_found {
        bottom -= missing.bottom;
    }
    let safe = Rect {
        x: left + INSET,
        y: top + INSET,
        w: INSET.mul_add(-2.0, right - left).max(0.0),
        h: INSET.mul_add(-2.0, bottom - top).max(0.0),
    };
    let finite = [safe.x, safe.y, safe.w, safe.h]
        .into_iter()
        .all(f32::is_finite);
    (finite && safe.w >= 24.0 && safe.h >= 16.0).then_some(safe)
}

#[cfg(test)]
mod tests {
    use super::{BarRoom, Free, Rect, clear_drag, clear_of_bars, overlays};

    const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    const PICTURE: Rect = rect(0.0, 0.0, 800.0, 600.0);
    const CARD: Rect = rect(350.0, 250.0, 100.0, 100.0);
    const CHIP: Rect = rect(393.0, 280.0, 14.0, 40.0);

    #[test]
    fn a_drag_keeps_its_whole_path_off_the_overlays() {
        let drag = |area, blocked: &[Rect], by| clear_drag(area, blocked, by, Free::Path);
        let by = (70.0, 20.0);
        assert_eq!(drag(PICTURE, &[], by), Some((365.0, 290.0)));
        assert_eq!(drag(PICTURE, &[CARD], by), Some((365.0, 360.0)));
        assert_eq!(drag(PICTURE, &[CHIP], by), Some((365.0, 360.0)));
        assert_eq!(drag(PICTURE, &[PICTURE], by), None);
        assert_eq!(drag(PICTURE, &[], (0.0, 0.0)), Some((400.0, 300.0)));
        let small = rect(0.0, 0.0, 100.0, 40.0);
        assert_eq!(drag(small, &[], (84.0, 0.0)), Some((8.0, 20.0)));
        assert_eq!(drag(small, &[], (86.0, 0.0)), None);
    }

    #[test]
    fn a_drag_with_a_free_start_may_cross_an_overlay() {
        let drag = |blocked: &[Rect]| clear_drag(PICTURE, blocked, (70.0, 20.0), Free::Start);
        assert_eq!(drag(&[CHIP]), Some((365.0, 290.0)));
        assert_eq!(drag(&[CARD]), Some((365.0, 360.0)));
        assert_eq!(drag(&[PICTURE]), None);
    }

    #[test]
    fn a_layer_over_the_whole_picture_is_no_overlay() {
        let found = [
            (rect(100.0, 100.0, 20.0, 10.0), 6.0),
            (rect(10.0, 10.0, 4.0, 4.0), 12.0),
            (PICTURE, 6.0),
            (rect(0.0, 0.0, 400.0, 600.0), 0.0),
            (rect(0.0, 0.0, 399.0, 600.0), 0.0),
        ];
        assert_eq!(
            overlays(PICTURE, &found),
            [
                rect(94.0, 94.0, 32.0, 22.0),
                rect(-2.0, -2.0, 28.0, 28.0),
                rect(0.0, 0.0, 399.0, 600.0),
            ]
        );
        assert_eq!(overlays(PICTURE, &[]), [] as [Rect; 0]);
    }

    /// One scroll area, its bars and the room kept for missing ones, and the clear part.
    struct Case<'a> {
        area: Rect,
        bars: &'a [Rect],
        missing: BarRoom,
        clear: Option<Rect>,
    }

    const fn case(
        area: Rect,
        bars: &[Rect],
        missing: BarRoom,
        clear: Option<Rect>,
    ) -> Case<'_> {
        Case {
            area,
            bars,
            missing,
            clear,
        }
    }

    #[test]
    fn the_clear_part_of_a_scroll_area_reserves_a_missing_bar_only_on_request() {
        const AREA: Rect = rect(0.0, 0.0, 100.0, 80.0);
        const NONE: BarRoom = BarRoom::NONE;
        const SIDE: BarRoom = BarRoom {
            side: 16.0,
            bottom: 0.0,
        };
        const BOTH: BarRoom = BarRoom {
            side: 16.0,
            bottom: 16.0,
        };
        const WHOLE: Option<Rect> = Some(rect(2.0, 2.0, 96.0, 76.0));
        const NARROWED: Option<Rect> = Some(rect(2.0, 2.0, 80.0, 76.0));
        for (nth, Case {
            area,
            bars,
            missing,
            clear,
        }) in [
            case(AREA, &[], NONE, WHOLE),
            case(AREA, &[], SIDE, NARROWED),
            case(AREA, &[], BOTH, Some(rect(2.0, 2.0, 80.0, 60.0))),
            case(AREA, &[rect(86.0, 0.0, 14.0, 80.0)], SIDE, NARROWED),
            case(
                AREA,
                &[rect(0.0, 0.0, 14.0, 80.0)],
                NONE,
                Some(rect(18.0, 2.0, 80.0, 76.0)),
            ),
            case(
                AREA,
                &[rect(0.0, 66.0, 100.0, 14.0)],
                NONE,
                Some(rect(2.0, 2.0, 96.0, 60.0)),
            ),
            case(
                AREA,
                &[rect(0.0, 0.0, 100.0, 14.0)],
                NONE,
                Some(rect(2.0, 18.0, 96.0, 60.0)),
            ),
            case(
                AREA,
                &[rect(86.0, 0.0, 14.0, 0.0), rect(200.0, 0.0, 14.0, 80.0)],
                SIDE,
                NARROWED,
            ),
            case(AREA, &[rect(40.0, 40.0, 10.0, 10.0)], NONE, WHOLE),
            case(
                rect(0.0, 0.0, 28.0, 20.0),
                &[],
                NONE,
                Some(rect(2.0, 2.0, 24.0, 16.0)),
            ),
            case(rect(0.0, 0.0, 27.0, 20.0), &[], NONE, None),
            case(rect(0.0, 0.0, 28.0, 19.0), &[], NONE, None),
            case(rect(0.0, 0.0, 26.0, 80.0), &[], SIDE, None),
            case(rect(f32::NAN, 0.0, 100.0, 80.0), &[], NONE, None),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(clear_of_bars(area, bars, missing), clear, "case {nth}");
        }
    }
}
