//! Where a second window of the app goes in the picture of a tutorial video.

use crate::screen_rect::Rect;

/// The room a window leaves to the edges of the picture and of its gap.
const MARGIN: f32 = 12.0;
/// The margin on both sides of one axis.
const MARGINS: f32 = 2.0 * MARGIN;
/// The side of the square around a pointed-at place that a window has to leave free.
const AROUND: f32 = 40.0;

/// The size a window has in a video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilmSize {
    /// The name of its `.slint` component.
    pub window: &'static str,
    /// The size it is filmed at where there is room.
    pub wanted: (f32, f32),
    /// The window's own minimum.
    pub least: (f32, f32),
}

const fn size(window: &'static str, wanted: f32, least: (f32, f32)) -> FilmSize {
    FilmSize {
        window,
        wanted: (wanted, 780.0),
        least,
    }
}

/// The film size of every secondary window of the app.
pub const FILM_SIZES: [FilmSize; 9] = [
    size("HelpWindow", 1100.0, (640.0, 420.0)),
    size("RoughPlannerWindow", 1180.0, (1040.0, 560.0)),
    size("RoughColourWindow", 1100.0, (1000.0, 600.0)),
    size("CompareWindow", 1100.0, (640.0, 480.0)),
    size("LocateWindow", 1100.0, (960.0, 560.0)),
    size("RigWindow", 1100.0, (900.0, 540.0)),
    size("ColorPatternWindow", 1100.0, (960.0, 640.0)),
    size("MaterialReferenceWindow", 1100.0, (640.0, 480.0)),
    size("PathsWindow", 1100.0, (378.0, 480.0)),
];

/// The size of the window whose Slint component is `window`.
#[must_use]
pub fn film_size(window: &str) -> Option<&'static FilmSize> {
    FILM_SIZES.iter().find(|size| size.window == window)
}

/// Whether the window `wanted` is to be drawn into the video while `current` is in it: `false`
/// when it is there already.
///
/// # Errors
///
/// Another window is still in the video.
pub fn may_attach(current: Option<&str>, wanted: &str) -> Result<bool, String> {
    match current {
        None => Ok(true),
        Some(current) if current == wanted => Ok(false),
        Some(current) => Err(format!(
            "the {current} window is still attached to the video; the {wanted} window cannot be attached too"
        )),
    }
}

/// The parts of an axis from 0 to `length` that no taken range covers.
fn gaps(length: f32, taken: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut ranges = taken.to_vec();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free = Vec::new();
    let mut from = 0.0_f32;
    for (start, end) in ranges {
        let until = start.min(length);
        if until > from {
            free.push((from, until));
        }
        from = from.max(end);
    }
    if from < length {
        free.push((from, length));
    }
    free
}

/// The first edges worth trying on one axis for a window of `size`, in whole pixels.
fn edges(length: f32, size: f32, taken: &[(f32, f32)]) -> Vec<f32> {
    let in_gaps = gaps(length, taken)
        .into_iter()
        .map(|(start, end)| start + (end - start - size) / 2.0);
    [(length - size) / 2.0, MARGIN, length - MARGIN - size]
        .into_iter()
        .chain(in_gaps)
        .map(f32::round)
        .collect()
}

/// The place nearest to the centre where a window of the wanted size covers none of `keep`.
fn full_size_place(
    frame: (f32, f32),
    wanted: (f32, f32),
    keep: &[Rect],
    across: &[(f32, f32)],
) -> Option<Rect> {
    let down: Vec<(f32, f32)> = keep.iter().map(|r| (r.y, r.y + r.h)).collect();
    let centre = ((frame.0 - wanted.0) / 2.0, (frame.1 - wanted.1) / 2.0);
    let away = |area: &Rect| (area.x - centre.0).hypot(area.y - centre.1);
    let tops = edges(frame.1, wanted.1, &down);
    edges(frame.0, wanted.0, across)
        .into_iter()
        .flat_map(|x| {
            tops.iter().map(move |&y| Rect {
                x,
                y,
                w: wanted.0,
                h: wanted.1,
            })
        })
        .filter(|area| {
            area.x >= MARGIN
                && area.y >= MARGIN
                && area.x + area.w <= frame.0 - MARGIN
                && area.y + area.h <= frame.1 - MARGIN
                && keep.iter().all(|kept| !area.overlaps(*kept))
        })
        .min_by(|a, b| away(a).total_cmp(&away(b)))
}

/// A smaller window in the widest room beside the kept areas.
fn narrowed_place(
    frame: (f32, f32),
    wanted: (f32, f32),
    least: (f32, f32),
    across: &[(f32, f32)],
) -> Option<Rect> {
    let (start, end) = gaps(frame.0, across)
        .into_iter()
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))?;
    let w = (end - start - MARGINS).min(wanted.0).floor();
    let h = (frame.1 - MARGINS).min(wanted.1).floor();
    (w >= least.0 && h >= least.1).then(|| Rect {
        x: (start + (end - start - w) / 2.0).round(),
        y: ((frame.1 - h) / 2.0).round(),
        w,
        h,
    })
}

/// Where a window goes in `frame` so that it covers none of `keep`: its wanted size where that
/// fits, else the widest room beside them, never under `least`.
#[must_use]
pub fn free_place(
    frame: (f32, f32),
    wanted: (f32, f32),
    least: (f32, f32),
    keep: &[Rect],
) -> Option<Rect> {
    let across: Vec<(f32, f32)> = keep.iter().map(|r| (r.x, r.x + r.w)).collect();
    full_size_place(frame, wanted, keep, &across)
        .or_else(|| narrowed_place(frame, wanted, least, &across))
}

/// Where the window `label`, which lies at `area`, has to go so that the point `at` of the main
/// window is free: `None` when it does not cover it.
///
/// # Errors
///
/// It covers the point and there is no other place for it.
pub fn way_clear(
    frame: (f32, f32),
    size: &FilmSize,
    label: &str,
    area: Rect,
    guide: Option<Rect>,
    at: (f32, f32),
) -> Result<Option<Rect>, String> {
    if !area.contains(at) {
        return Ok(None);
    }
    let around = Rect {
        x: at.0 - AROUND / 2.0,
        y: at.1 - AROUND / 2.0,
        w: AROUND,
        h: AROUND,
    };
    let keep: Vec<Rect> = guide.into_iter().chain([around]).collect();
    free_place(frame, size.wanted, size.least, &keep)
        .map(Some)
        .ok_or_else(|| {
            format!(
                "the control at ({:.0}, {:.0}) lies under the {label} window",
                at.0, at.1
            )
        })
}
