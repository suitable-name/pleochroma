use super::{LiveLayerGeometry, LiveLayerWarning, Rect};

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

const VIEWPORT: Rect = rect(64.0, 180.0, 564.0, 251.0);
const FITTING_STATUS: Rect = rect(356.0, 395.0, 272.0, 36.0);
const FITTING_FIGURES: Rect = rect(76.0, 395.0, 280.0, 36.0);

const fn layout<'a>() -> LiveLayerGeometry<'a> {
    LiveLayerGeometry {
        window: rect(0.0, 0.0, 640.0, 480.0),
        viewport: VIEWPORT,
        diagnostics: Some(rect(326.0, 192.0, 290.0, 93.0)),
        status: Some(FITTING_STATUS),
        warning: None,
        figures: Some(FITTING_FIGURES),
    }
}

fn actions(y: f32) -> [(String, Rect); 2] {
    [
        ("Undo Last Change".to_owned(), rect(414.0, y, 158.0, 28.0)),
        ("Hide This Message".to_owned(), rect(582.0, y, 28.0, 28.0)),
    ]
}

#[test]
fn the_narrow_status_cannot_cover_undo_and_the_card_cannot_be_clipped() {
    // Approximate logical bounds of the overlapping pill and clipped card in the 2x capture.
    let actions = actions(368.0);
    let mut shot = layout();
    shot.diagnostics = Some(rect(326.0, 192.0, 290.0, 124.0));
    shot.warning = Some(LiveLayerWarning {
        slot: rect(64.0, 324.0, 564.0, 78.0),
        bounds: rect(76.0, 324.0, 540.0, 78.0),
        actions: &actions,
    });
    shot.status = Some(rect(360.0, 384.0, 256.0, 36.0));
    shot.figures = Some(rect(76.0, 410.0, 307.0, 36.0));

    let failure = shot.check(true).expect_err("Undo is obscured");
    assert!(failure.contains("overlaps Undo Last Change"), "{failure}");

    shot.status = Some(rect(360.0, 402.0, 256.0, 29.0));
    let failure = shot.check(true).expect_err("the card is clipped");
    assert!(
        failure.contains("EditFigures") && failure.contains("clipped"),
        "{failure}"
    );
}

#[test]
fn the_shot_accepts_touching_edges_and_only_intentional_absences() {
    let mut shot = layout();
    assert_eq!(shot.check(false), Ok(()));
    assert!(
        shot.check(true)
            .is_err_and(|error| error.contains("EditProblemBanner"))
    );

    let actions = actions(310.0);
    shot.warning = Some(LiveLayerWarning {
        slot: rect(64.0, 285.0, 564.0, 62.0),
        bounds: rect(76.0, 285.0, 540.0, 62.0),
        actions: &actions,
    });
    assert_eq!(shot.check(true), Ok(()));
    assert!(
        shot.check(false)
            .is_err_and(|error| error.contains("without a current problem"))
    );

    shot.figures = None;
    assert!(
        shot.check(true)
            .is_err_and(|error| error.contains("EditFigures"))
    );

    // The slot gains one pixel, leaving only 47 px including the two clearances.
    let warning = shot.warning.as_mut().expect("the warning is mounted");
    warning.slot.h += 1.0;
    warning.bounds.h += 1.0;
    assert_eq!(shot.check(true), Ok(()));

    shot.warning = None;
    assert!(
        shot.check(false)
            .is_err_and(|error| error.contains("EditFigures"))
    );
}

#[test]
fn the_shot_rejects_missing_invalid_and_fractionally_clipped_bounds() {
    let mut shot = layout();
    shot.diagnostics = None;
    assert!(
        shot.check(false)
            .is_err_and(|error| error.contains("OpticalPanel"))
    );
    shot = layout();
    shot.status = None;
    assert!(
        shot.check(false)
            .is_err_and(|error| error.contains("StatusPill"))
    );

    shot = layout();
    for invalid in [
        rect(326.0, 192.0, 0.0, 124.0),
        rect(326.0, 192.0, 290.0, 0.0),
        rect(326.0, 192.0, -1.0, 124.0),
        rect(f32::NAN, 192.0, 290.0, 124.0),
        rect(326.0, 192.0, 290.0, f32::INFINITY),
        rect(f32::MAX, 192.0, f32::MAX, 124.0),
    ] {
        shot.diagnostics = Some(invalid);
        assert!(
            shot.check(false)
                .is_err_and(|error| error.contains("invalid bounds"))
        );
    }
    for clipped in [
        rect(63.75, 192.0, 290.0, 93.0),
        rect(326.0, 179.75, 290.0, 93.0),
        rect(326.0, 192.0, 302.25, 93.0),
        rect(326.0, 339.0, 290.0, 92.25),
    ] {
        shot.diagnostics = Some(clipped);
        assert!(
            shot.check(false)
                .is_err_and(|error| error.contains("clipped"))
        );
    }
}

#[test]
fn the_shot_requires_both_warning_buttons_and_disjoint_mounted_overlays() {
    let actions = actions(326.0);
    let mut shot = layout();
    let bounds = rect(76.0, 300.0, 540.0, 60.0);
    let warning_area = rect(64.0, 300.0, 564.0, 60.0);
    for (only, missing) in [(0, "Hide This Message"), (1, "Undo Last Change")] {
        shot.warning = Some(LiveLayerWarning {
            slot: warning_area,
            bounds,
            actions: &actions[only..=only],
        });
        assert!(shot.check(true).is_err_and(|error| error.contains(missing)));
    }

    let mut clipped_actions = actions.clone();
    clipped_actions[1].1 = rect(600.0, 326.0, 28.0, 28.0);
    shot.warning = Some(LiveLayerWarning {
        slot: warning_area,
        bounds,
        actions: &clipped_actions,
    });
    assert!(
        shot.check(true)
            .is_err_and(|error| error.contains("Hide This Message") && error.contains("clipped"))
    );

    let mut overlapping_actions = actions.clone();
    overlapping_actions[1].1 = rect(571.0, 326.0, 28.0, 28.0);
    shot.warning = Some(LiveLayerWarning {
        slot: warning_area,
        bounds,
        actions: &overlapping_actions,
    });
    let failure = shot
        .check(true)
        .expect_err("the buttons overlap each other");
    assert!(
        failure.contains("Undo Last Change") && failure.contains("overlaps Hide This Message"),
        "{failure}"
    );

    shot.warning = Some(LiveLayerWarning {
        slot: rect(64.0, 300.0, 564.0, 59.0),
        bounds,
        actions: &actions,
    });
    assert!(
        shot.check(true)
            .is_err_and(|error| error.contains("EditProblemBanner") && error.contains("clipped"))
    );

    shot.warning = Some(LiveLayerWarning {
        slot: warning_area,
        bounds,
        actions: &actions,
    });
    shot.status = Some(rect(80.0, 307.0, 60.0, 36.0));
    assert!(
        shot.check(true)
            .is_err_and(|error| error.contains("overlaps EditProblemBanner"))
    );

    shot.status = Some(FITTING_STATUS);
    shot.figures = Some(rect(76.0, 359.0, 280.0, 36.0));
    let failure = shot.check(true).expect_err("the card overlaps the warning");
    assert!(
        failure.starts_with("EditProblemBanner") && failure.contains("overlaps EditFigures"),
        "{failure}"
    );

    shot = layout();
    shot.figures = Some(rect(76.0, 395.0, 281.0, 36.0));
    assert!(
        shot.check(false)
            .is_err_and(|error| error.contains("overlaps EditFigures"))
    );
}

#[test]
fn the_diagnostics_panel_cannot_occlude_other_live_overlays() {
    let actions = actions(326.0);
    let warning = LiveLayerWarning {
        slot: rect(64.0, 300.0, 564.0, 60.0),
        bounds: rect(76.0, 300.0, 540.0, 60.0),
        actions: &actions,
    };
    for (diagnostics, banner, occluded) in [
        (rect(356.0, 375.0, 272.0, 21.0), None, "StatusPill"),
        (
            rect(326.0, 240.0, 290.0, 61.0),
            Some(warning),
            "EditProblemBanner",
        ),
        (rect(76.0, 374.0, 280.0, 22.0), None, "EditFigures"),
    ] {
        let shot = LiveLayerGeometry {
            diagnostics: Some(diagnostics),
            warning: banner,
            ..layout()
        };
        let failure = shot
            .check(banner.is_some())
            .expect_err("diagnostics occlude an overlay");
        assert!(
            failure.starts_with("OpticalPanel")
                && failure.contains(&format!("overlaps {occluded}")),
            "{failure}"
        );
    }
}
