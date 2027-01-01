//! Tests of the pairing dialog's decisions. Each test says which change to `pair/machine.rs`
//! makes it fail.

use super::*;

fn open_on(mode: i32) -> State {
    step(State::closed(), Event::Open { mode }).0
}

/// An open dialog showing code `id` for the request it made.
fn showing(id: u64) -> State {
    let s = open_on(0);
    let generation = s.generation;
    step(
        s,
        Event::Issued {
            generation,
            current_backend: true,
            code: Some(TokenId(id)),
        },
    )
    .0
}

fn tick(s: State, ran_out: bool, focused: bool) -> (State, Vec<Action>) {
    step(s, Event::Tick { ran_out, focused })
}

/// Fails when `Open` stops releasing the previous code first or stops asking for a new one.
#[test]
fn opening_releases_the_old_code_and_asks_for_a_new_one() {
    let (s, actions) = step(State::closed(), Event::Open { mode: 1 });
    assert!(s.open);
    assert_eq!(s.mode, 1);
    assert_eq!(s.stage, Stage::Making);
    assert_eq!(
        actions,
        vec![Action::CancelCode, Action::RequestCode { generation: 1 }]
    );
}

/// The cancels the user starts (open, close, another tab, "Show a new code") are
/// `CancelCode`, whose refusal is shown in the dialog; the cancels the dialog makes by itself
/// (a code that ended, a failure, the coordinator stopping) stay `ReleaseCode`, and quitting
/// stays `ReleaseAtQuit`: those only log. Fails when one of them changes kind.
#[test]
fn only_a_cancel_the_user_started_is_one_the_dialog_reports() {
    let first = |actions: Vec<Action>| actions[0].clone();
    assert_eq!(
        first(step(State::closed(), Event::Open { mode: 0 }).1),
        Action::CancelCode
    );
    assert_eq!(first(step(showing(7), Event::Close).1), Action::CancelCode);
    assert_eq!(
        first(step(showing(7), Event::NewCode).1),
        Action::CancelCode
    );
    assert_eq!(
        first(step(showing(7), Event::SwitchMode(1)).1),
        Action::CancelCode
    );

    assert_eq!(
        first(step(showing(7), Event::CoordinatorStopped).1),
        Action::ReleaseCode
    );
    assert_eq!(
        first(step(showing(7), Event::ShowFailed).1),
        Action::ReleaseCode
    );
    let ended = Event::CodeEnded {
        id: TokenId(7),
        focused: false,
    };
    assert_eq!(first(step(showing(7), ended).1), Action::ReleaseCode);
    assert_eq!(
        first(step(showing(7), Event::Quit).1),
        Action::ReleaseAtQuit
    );
}

/// Fails when the tab number is no longer clamped to 0 or 1.
#[test]
fn a_tab_number_outside_the_two_is_clamped() {
    assert_eq!(open_on(9).mode, 1);
    assert_eq!(open_on(-3).mode, 0);
}

/// Fails when an answer is accepted although a newer request was made (the generation check
/// is dropped or compared with `<=`).
#[test]
fn an_answer_to_an_older_request_is_cancelled_not_shown() {
    let s = open_on(0);
    let (s, _) = step(s, Event::NewCode);
    assert_eq!(s.generation, 2);
    let (after, actions) = step(
        s.clone(),
        Event::Issued {
            generation: 1,
            current_backend: true,
            code: Some(TokenId(5)),
        },
    );
    assert_eq!(actions, vec![Action::CancelLate]);
    assert_eq!(after, s, "a stale answer changes nothing");
}

/// Fails when the answer of a coordinator that is no longer shown is shown.
#[test]
fn an_answer_of_another_coordinator_is_cancelled_not_shown() {
    let s = open_on(0);
    let generation = s.generation;
    let (after, actions) = step(
        s.clone(),
        Event::Issued {
            generation,
            current_backend: false,
            code: Some(TokenId(5)),
        },
    );
    assert_eq!(actions, vec![Action::CancelLate]);
    assert_eq!(after, s);
}

/// Fails when a late answer is shown after the dialog closed (the `open` check is dropped).
#[test]
fn a_late_answer_after_close_is_cancelled() {
    let s = open_on(0);
    let generation = s.generation;
    let (s, _) = step(s, Event::Close);
    let (s, actions) = step(
        s,
        Event::Issued {
            generation,
            current_backend: true,
            code: Some(TokenId(2)),
        },
    );
    assert_eq!(actions, vec![Action::CancelLate]);
    assert_eq!(s.live, None);
}

/// Fails when a failed request is not shown, or when a failed late request does anything.
#[test]
fn a_failed_request_shows_the_problem_and_a_stale_failure_is_silent() {
    let s = open_on(0);
    let generation = s.generation;
    let (shown, actions) = step(
        s.clone(),
        Event::Issued {
            generation,
            current_backend: true,
            code: None,
        },
    );
    assert_eq!(actions, vec![Action::ShowProblem]);
    assert_eq!(shown.stage, Stage::Problem);
    let (_, actions) = step(
        s,
        Event::Issued {
            generation: generation + 1,
            current_backend: true,
            code: None,
        },
    );
    assert_eq!(actions, Vec::<Action>::new());
}

/// Fails when closing leaves the code live or leaves the generation where it was (a late answer
/// would then still match).
#[test]
fn closing_cancels_the_code_and_outdates_every_answer() {
    let s = showing(7);
    let before = s.generation;
    let (s, actions) = step(s, Event::Close);
    assert_eq!(actions, vec![Action::CancelCode, Action::CloseDialog]);
    assert!(!s.open);
    assert_eq!(s.live, None);
    assert_eq!(s.generation, before + 1);
}

/// Fails when quitting does not wait for the cancel (`ReleaseAtQuit` becomes `ReleaseCode`) or
/// leaves the dialog open.
#[test]
fn quitting_releases_at_quit_and_closes() {
    let (s, actions) = step(showing(7), Event::Quit);
    assert_eq!(actions, vec![Action::ReleaseAtQuit]);
    assert!(!s.open);
    assert_eq!(s.live, None);
}

/// Fails when the same tab restarts the code (the equal-tab check is dropped) or when a tab
/// change keeps the previous code.
#[test]
fn another_tab_replaces_the_code_and_the_same_tab_does_nothing() {
    let s = showing(7);
    let (same, actions) = step(s.clone(), Event::SwitchMode(0));
    assert_eq!(actions, Vec::<Action>::new());
    assert_eq!(same, s);
    let (other, actions) = step(s, Event::SwitchMode(1));
    assert_eq!(other.mode, 1);
    assert_eq!(other.live, None);
    assert_eq!(
        actions,
        vec![Action::CancelCode, Action::RequestCode { generation: 2 }]
    );
}

/// Fails when "Show a new code" keeps the count of automatic refreshes.
#[test]
fn a_click_on_new_code_resets_the_refresh_count() {
    let mut s = showing(7);
    s.refreshes = MAX_AUTO_REFRESHES;
    let (s, _) = step(s, Event::NewCode);
    assert_eq!(s.refreshes, 0);
}

/// Fails when a closed dialog reacts to a click (the `open` guard on `NewCode` is dropped).
#[test]
fn a_click_on_a_closed_dialog_does_nothing() {
    let (s, actions) = step(State::closed(), Event::NewCode);
    assert_eq!(actions, Vec::<Action>::new());
    assert_eq!(s, State::closed());
}

/// Fails when a focused window does not replace an expired code, or the count is not kept.
#[test]
fn an_expired_code_is_replaced_while_the_window_has_the_focus() {
    let (s, actions) = tick(showing(7), true, true);
    assert_eq!(s.refreshes, 1);
    assert_eq!(s.live, None);
    assert_eq!(
        actions,
        vec![Action::ReleaseCode, Action::RequestCode { generation: 2 }]
    );
}

/// Fails when a background window refreshes, or when it forgets to replace the code once the
/// owner is back.
#[test]
fn a_code_that_runs_out_in_the_background_waits_for_the_owner() {
    let (s, actions) = tick(showing(7), true, false);
    assert_eq!(s.stage, Stage::Expired);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowExpired]);
    let (s, actions) = tick(s, false, false);
    assert!(actions.is_empty(), "still in the background");
    let (s, actions) = tick(s, false, true);
    assert_eq!(s.refreshes, 1);
    assert_eq!(actions, vec![Action::RequestCode { generation: 2 }]);
}

/// Fails when the limit of five automatic refreshes is raised, dropped or compared with `>`.
#[test]
fn the_sixth_expiry_in_a_row_pauses() {
    let mut s = showing(7);
    s.refreshes = MAX_AUTO_REFRESHES;
    let (s, actions) = tick(s, true, true);
    assert_eq!(s.stage, Stage::Paused);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowPaused]);
    let (_, actions) = tick(s, false, true);
    assert!(actions.is_empty(), "a paused dialog waits for a click");
}

/// Fails when a tick that is not out of time expires the code.
#[test]
fn a_tick_with_time_left_does_nothing() {
    let s = showing(7);
    let (after, actions) = tick(s.clone(), false, true);
    assert_eq!(actions, Vec::<Action>::new());
    assert_eq!(after, s);
}

/// Fails when an event about another code ends the live one (the id comparison is dropped).
#[test]
fn only_the_live_code_ends_with_its_own_event() {
    let s = showing(7);
    let (after, actions) = step(
        s.clone(),
        Event::CodeEnded {
            id: TokenId(8),
            focused: true,
        },
    );
    assert_eq!(actions, Vec::<Action>::new());
    assert_eq!(after, s);
    let (after, actions) = step(
        s,
        Event::CodeEnded {
            id: TokenId(7),
            focused: false,
        },
    );
    assert_eq!(after.stage, Stage::Expired);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowExpired]);
}

/// Fails when a stopped coordinator leaves the code live or shows no problem, or when a stop
/// without a code shows one.
#[test]
fn a_stopped_coordinator_releases_the_code_and_shows_the_problem() {
    let (s, actions) = step(showing(7), Event::CoordinatorStopped);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowProblem]);
    assert_eq!(s.live, None);
    assert_eq!(s.stage, Stage::Problem);
    let (_, actions) = step(open_on(0), Event::CoordinatorStopped);
    assert!(actions.is_empty(), "no code on show: nothing to release");
}

/// The dialog's decisions are a pure state machine. One walk over the generation of a
/// request, a late answer, a claim and an expiry. Fails when any of the four changes.
#[test]
fn generation_late_answer_claim_and_expiry_are_decided_without_a_window() {
    let s = open_on(0);
    let first = s.generation;
    let (s, _) = step(s, Event::NewCode);
    assert_eq!(s.generation, first + 1);
    let late = Event::Issued {
        generation: first,
        current_backend: true,
        code: Some(TokenId(1)),
    };
    assert_eq!(step(s, late).1, vec![Action::CancelLate]);
    let (paired, actions) = step(showing(7), Event::Claimed);
    assert_eq!(paired.stage, Stage::Paired);
    assert_eq!(actions, vec![Action::ClearClipboard, Action::ShowPaired]);
    let (expired, actions) = tick(showing(7), true, false);
    assert_eq!(expired.stage, Stage::Expired);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowExpired]);
}

/// Fails when a claim without a live code pairs the dialog, or a claim leaves the code live.
#[test]
fn a_claim_pairs_only_while_a_code_is_live() {
    let (s, actions) = step(showing(7), Event::Claimed);
    assert_eq!(actions, vec![Action::ClearClipboard, Action::ShowPaired]);
    assert_eq!(s.live, None);
    assert_eq!(s.stage, Stage::Paired);
    let (_, actions) = step(s, Event::Claimed);
    assert!(actions.is_empty(), "the code was used once");
    let (_, actions) = step(open_on(0), Event::Claimed);
    assert_eq!(actions, Vec::<Action>::new());
}

/// Fails when a code that cannot be drawn stays live or the problem is not shown.
#[test]
fn a_code_that_cannot_be_drawn_is_released_and_reported() {
    let (s, actions) = step(showing(7), Event::ShowFailed);
    assert_eq!(actions, vec![Action::ReleaseCode, Action::ShowProblem]);
    assert_eq!(s.live, None);
    assert_eq!(s.stage, Stage::Problem);
}
