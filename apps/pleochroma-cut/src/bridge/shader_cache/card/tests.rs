//! Tests of the card of the shader cache build: what it says, when it is up and what Hide does.

use super::*;
use crate::bridge::shader_cache::{job::path_end, progress::tests::job};
use pleochroma_cut_ui_units::on_ui_thread;

/// The card is up while it came up, was not hidden and the job runs or lingers; Hide takes it
/// away at once and for good.
#[test]
fn a_hidden_card_stays_away_while_the_build_runs() {
    let at = Instant::now();
    let card = |shown, dismissed, finished| Card {
        started: at,
        baseline: 0,
        shown,
        strip: false,
        dismissed,
        finished,
        activity: None,
    };
    // (shown, hidden, the job ended at its start, it runs, milliseconds after the start, up)
    for (shown, dismissed, ended, running, millis, up) in [
        (true, false, false, true, 0, true),
        (false, false, false, true, 0, false),
        (true, true, false, true, 0, false),
        (true, false, true, false, 3_999, true),
        (true, false, true, false, 4_000, false),
        (true, true, true, false, 1_000, false),
        (true, false, false, false, 0, false),
    ] {
        let subject = card(shown, dismissed, ended.then_some(at));
        assert_eq!(
            card_is_up(&subject, running, at + Duration::from_millis(millis)),
            up,
            "{shown} {dismissed} {ended} {running} {millis}"
        );
    }

    on_ui_thread(|| {
        let at = Instant::now();
        let mut card = Card {
            started: at,
            baseline: 0,
            shown: true,
            strip: false,
            dismissed: false,
            finished: None,
            activity: None,
        };
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<ShaderCacheModel>();
        model.set_visible(true);
        hide(&ui, &mut card);
        assert!(!model.get_visible());
        assert!(card.dismissed);
        assert!(!card_is_up(&card, true, at));
    });
}

#[test]
fn the_card_and_the_stage_use_one_name() {
    let progress = Progress {
        running: true,
        ray: Bar::ready(1),
        path: Bar::running(0, 0),
        ..Progress::default()
    };
    assert_eq!(
        Some(card_text(&progress).title.to_owned()),
        progress.stage_text()
    );
    assert_eq!(
        progress.stage_text().as_deref(),
        Some("Building the Shader Cache")
    );
    // The words stand in the code once, in `JOB_NAME`: every other place uses the constant.
    let words = concat!("\"Building the ", "Shader Cache\"");
    let shipped = |code: &'static str| code.split("#[cfg(test)]").next().unwrap_or_default();
    assert_eq!(
        shipped(include_str!("../progress.rs")).matches(words).count(),
        1
    );
    assert_eq!(shipped(include_str!("../card.rs")).matches(words).count(), 0);
}

#[test]
fn a_row_pulses_while_its_steps_are_unknown() {
    for ((ray, path), expected) in [
        (
            (Bar::ready(1), Bar::running(0, 0)),
            (false, true, "Starting"),
        ),
        (
            (Bar::ready(1), Bar::running(0, 9)),
            (false, false, "0 of 9"),
        ),
        (
            (Bar::running(0, 1), Bar::default()),
            (true, false, "Waiting"),
        ),
        ((Bar::ready(1), Bar::ready(9)), (false, false, "Ready")),
        (
            (Bar::UNAVAILABLE, Bar::UNAVAILABLE),
            (false, false, "Not Available"),
        ),
    ] {
        let text = card_text(&Progress {
            ray,
            path,
            ..job(true, 0)
        });
        assert_eq!(
            (text.ray_busy, text.path_busy, text.path.as_str()),
            expected,
            "{ray:?} {path:?}"
        );
    }
}

#[test]
fn a_cached_start_that_turns_fresh_shows_the_card_from_that_step_on() {
    let late = SHOW_AFTER * 20;
    assert!(!job(false, 3).card_due(late), "three cached steps: hidden");
    // The fourth step compiled a kernel the cache did not have.
    let turned = job(true, 3);
    assert!(turned.card_due(late), "shown at once, delay long past");
    assert_eq!(card_text(&turned).path, "3 of 9", "with the true progress");
}

#[test]
fn the_card_counts_the_steps_and_says_how_the_build_ended() {
    let progress = Progress {
        running: true,
        ray: Bar::ready(1),
        path: Bar::running(3, 9),
        persistent: Some(true),
        fresh: true,
    };
    let text = card_text(&progress);
    assert_eq!(text.title, "Building the Shader Cache");
    assert_eq!(text.ray, "Ready");
    assert_eq!(text.path, "3 of 9");
    assert_eq!(text.note, NOTE_ONCE);

    let every_start = Progress {
        running: false,
        path: Bar::ready(2),
        persistent: Some(false),
        ..progress
    };
    let text = card_text(&every_start);
    assert_eq!(text.title, "Shader Cache Ready");
    assert_eq!(text.path, "Ready");
    assert_eq!(text.note, NOTE_EVERY_START);

    let stopped = Progress {
        running: false,
        path: Bar::stopped(4, 9),
        ..progress
    };
    let text = card_text(&stopped);
    assert_eq!(text.title, "Shader Cache Partly Built");
    assert_eq!(text.path, "Built 4 of 9");
    assert_eq!(text.note, NOTE_PARTIAL);

    let none = Progress {
        running: false,
        ray: Bar::UNAVAILABLE,
        path: Bar::UNAVAILABLE,
        persistent: None,
        fresh: false,
    };
    assert_eq!(card_text(&none).title, "Shader Cache Not Built");
    assert_eq!(card_text(&none).path, "Not Available");
    assert_eq!(
        card_text(&none).note,
        NOTE_ONCE,
        "no driver claim without a device"
    );
}

#[test]
fn the_build_is_ready_only_when_every_step_is_settled() {
    assert_eq!(path_end(true, false, 9, 9), Bar::ready(9));
    assert_eq!(path_end(true, false, 8, 9), Bar::stopped(8, 9));
    assert_eq!(path_end(true, true, 9, 9), Bar::UNAVAILABLE);
    assert_eq!(path_end(false, false, 0, 0), Bar::UNAVAILABLE);
    assert_eq!(path_end(true, false, 0, 0), Bar::ready(0));

    let text = card_text(&Progress {
        running: false,
        path: Bar::stopped(8, 9),
        ..job(true, 8)
    });
    assert_eq!(text.title, "Shader Cache Partly Built");
    assert_eq!(text.path, "Built 8 of 9");
    assert_eq!(text.note, NOTE_PARTIAL);
    assert!(NOTE_PARTIAL.ends_with(
        "Some shaders were not built; they compile when a renderer first needs them."
    ));
}
