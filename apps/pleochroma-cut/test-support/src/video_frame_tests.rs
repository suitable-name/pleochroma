//! Tests of the place and size of the second window in a tutorial video.

use std::collections::BTreeSet;

use pleochroma_rules::{SlintTree, flat};

use crate::{
    app_source::{source, sources},
    screen_rect::Rect,
    video_frame::{FILM_SIZES, film_size, free_place, may_attach, way_clear},
};

const FRAME: (f32, f32) = (1920.0, 1080.0);
const PANEL: Rect = rect(1276.0, 145.0, 260.0, 506.0);

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn one_window_is_in_the_video_at_a_time() {
    assert_eq!(may_attach(None, "Compare"), Ok(true));
    assert_eq!(may_attach(Some("Compare"), "Compare"), Ok(false));
    assert_eq!(
        may_attach(Some("Rough Planner"), "Help"),
        Err("the Rough Planner window is still attached to the video; the Help window cannot be attached too".to_owned())
    );
}

/// One case of the placing: the frame, the sizes, the kept areas and the place.
struct Place {
    frame: (f32, f32),
    wanted: (f32, f32),
    least: (f32, f32),
    keep: Vec<Rect>,
    expected: Option<Rect>,
}

fn planner(keep: &[Rect], expected: Option<Rect>) -> Place {
    Place {
        frame: FRAME,
        wanted: (1180.0, 780.0),
        least: (1040.0, 560.0),
        keep: keep.to_vec(),
        expected,
    }
}

fn help(keep: &[Rect], expected: Option<Rect>) -> Place {
    Place {
        frame: FRAME,
        wanted: (1100.0, 780.0),
        least: (640.0, 480.0),
        keep: keep.to_vec(),
        expected,
    }
}

#[test]
fn a_window_never_covers_what_must_stay_visible() {
    let cases = [
        planner(&[], Some(rect(370.0, 150.0, 1180.0, 780.0))),
        planner(&[PANEL], Some(rect(48.0, 150.0, 1180.0, 780.0))),
        planner(
            &[rect(1275.0, 145.0, 261.0, 506.0)],
            Some(rect(48.0, 150.0, 1180.0, 780.0)),
        ),
        help(
            &[rect(1036.0, 145.0, 260.0, 506.0)],
            Some(rect(12.0, 150.0, 1012.0, 780.0)),
        ),
        planner(&[rect(1036.0, 145.0, 260.0, 506.0)], None),
        planner(
            &[PANEL, rect(80.0, 480.0, 40.0, 40.0)],
            Some(rect(132.0, 150.0, 1132.0, 780.0)),
        ),
        help(
            &[rect(0.0, 0.0, 1920.0, 200.0)],
            Some(rect(410.0, 250.0, 1100.0, 780.0)),
        ),
        Place {
            frame: (1000.0, 700.0),
            ..help(&[], Some(rect(12.0, 12.0, 976.0, 676.0)))
        },
        Place {
            frame: (1920.0, 500.0),
            ..planner(&[], None)
        },
        help(&[rect(0.0, 0.0, 1920.0, 1080.0)], None),
        help(
            &[
                rect(1000.0, 0.0, 400.0, 1080.0),
                rect(1200.0, 0.0, 720.0, 1080.0),
            ],
            Some(rect(12.0, 150.0, 976.0, 780.0)),
        ),
    ];
    for (row, case) in cases.iter().enumerate() {
        let found = free_place(case.frame, case.wanted, case.least, &case.keep);
        assert_eq!(found, case.expected, "row {}", row + 1);
        if let Some(area) = found {
            assert!(case.keep.iter().all(|kept| !area.overlaps(*kept)), "row {}", row + 1);
            assert!(area.x >= 12.0 && area.y >= 12.0, "row {}", row + 1);
            assert!(area.x + area.w <= case.frame.0 - 12.0, "row {}", row + 1);
            assert!(area.y + area.h <= case.frame.1 - 12.0, "row {}", row + 1);
        }
    }
}

#[test]
fn a_covered_control_moves_the_window_or_stops_the_video() {
    let area = rect(48.0, 150.0, 1180.0, 780.0);
    let planner = film_size("RoughPlannerWindow").unwrap_or_else(|| panic!("no planner size"));
    let manual = film_size("HelpWindow").unwrap_or_else(|| panic!("no help size"));
    let clear = |guide, at| way_clear(FRAME, planner, "Rough Planner", area, guide, at);
    assert_eq!(clear(Some(PANEL), (1482.0, 626.0)), Ok(None));
    assert_eq!(clear(Some(PANEL), (1228.0, 500.0)), Ok(None));
    let corner = (48.0, 150.0);
    assert!(clear(None, corner).is_ok_and(|moved| moved.is_some_and(|to| !to.contains(corner))));
    assert_eq!(
        clear(Some(PANEL), (100.0, 500.0)),
        Ok(Some(rect(132.0, 150.0, 1132.0, 780.0)))
    );
    assert_eq!(
        clear(Some(PANEL), (700.0, 500.0)),
        Err("the control at (700, 500) lies under the Rough Planner window".to_owned())
    );
    assert_eq!(
        clear(None, (700.0, 500.0)),
        Ok(Some(rect(728.0, 150.0, 1180.0, 780.0)))
    );
    assert_eq!(
        way_clear(FRAME, manual, "Help", area, Some(PANEL), (700.0, 500.0)),
        Ok(Some(rect(12.0, 150.0, 656.0, 780.0)))
    );
}

/// The pixels of a minimum: a plain length, or the sum of the Paths gallery's numbers.
fn pixels(value: &str) -> f32 {
    if value == "PathsMetrics.card_min + PathsMetrics.chrome" {
        let gallery = source("ui/components/paths_gallery.slint");
        let tree = SlintTree::new(&gallery);
        let id = tree
            .blocks()
            .iter()
            .position(|block| block.component.as_deref() == Some("PathsMetrics"))
            .unwrap_or_else(|| panic!("no PathsMetrics"));
        let bindings = tree.bindings(id);
        let number = |name: &str| {
            let found = bindings.iter().find(|binding| binding.name == name);
            pixels(&found.unwrap_or_else(|| panic!("no {name}")).value)
        };
        let chrome = bindings.iter().find(|binding| binding.name == "chrome");
        assert_eq!(
            chrome.map(|binding| flat(&binding.value)).as_deref(),
            Some("2 * root.frame_padding + root.scroll_bar")
        );
        return 2.0f32.mul_add(number("frame-padding"), number("scroll-bar")) + number("card-min");
    }
    value
        .strip_suffix("px")
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("{value:?} is no length"))
}

#[test]
fn the_film_sizes_respect_the_windows_own_minimum() {
    let mut windows = BTreeSet::new();
    for file in sources("ui", "slint") {
        let tree = SlintTree::new(&file);
        for (id, block) in tree.blocks().iter().enumerate() {
            let Some(name) = block.component.as_deref() else {
                continue;
            };
            if block.kind != "Window" || name == "MainWindow" {
                continue;
            }
            let bindings = tree.bindings(id);
            let least = |wanted: &str| {
                let found = bindings.iter().find(|binding| binding.name == wanted);
                pixels(&found.unwrap_or_else(|| panic!("{name}: no {wanted}")).value)
            };
            let size = film_size(name).unwrap_or_else(|| panic!("{name} has no film size"));
            assert_eq!(
                size.least,
                (least("min-width"), least("min-height")),
                "{name}"
            );
            assert!(
                size.wanted.0 >= size.least.0 && size.wanted.1 >= size.least.1,
                "{name}"
            );
            let width = if name == "RoughPlannerWindow" {
                1180.0
            } else {
                1100.0
            };
            assert_eq!(size.wanted, (width, 780.0), "{name}");
            assert!(windows.insert(name.to_owned()), "{name} stands twice");
        }
    }
    assert_eq!(windows.len(), 9, "{windows:?}");
    let named: BTreeSet<&str> = FILM_SIZES.iter().map(|size| size.window).collect();
    assert_eq!(named.len(), FILM_SIZES.len());
    assert_eq!(film_size("MainWindow"), None);
}
