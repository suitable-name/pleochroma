//! Window checks of the saved-value pages: the own render lane on Render computers, the restart
//! note of Settings (remote), the Add a render computer dialog's name, and the problem of Help
//! another coordinator. (Accept any certificate has unit tests in `settings.rs` that need no
//! process-global settings store.) They wire the real page to a `FakeBackend` and assert properties, texts and the
//! calls the backend received, never pixels. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- pagesb_`).

use super::gui_parts::{Check, expect, labelled, until, window};
use pleochroma_net::admin::status::{SettingField, SettingsPatch};
use pleochroma_worker::{
    control::{
        backend::{CoordinatorState, CoordinatorStatus},
        status::StartValues,
    },
    gui::{
        app::{
            ActiveBackend, AppWindow, PairState, RenderState, SettingsState, ShellState,
            WorkerModeState,
        },
        pages::{self, pair, render, settings, worker_mode},
        util::{mask_link, timer},
    },
    test_support::gui::{FakeBackend, RecordingBackend},
};
use slint::ComponentHandle;
use std::{sync::Arc, time::Duration};
use uiprobe::{ElementHandle, prelude::*, screenshot};

pub mod worker_flow;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 21] = [
    (
        "pagesb_render_page_asks_the_coordinator_only_capabilities_status_and_events_on_the_ui_thread",
        render_ui_thread_calls_only_reads,
    ),
    (
        "pagesb_render_add_dialog_shows_the_shared_code_block",
        add_dialog_uses_the_shared_block,
    ),
    (
        "pagesb_settings_access_code_dialog_shows_the_shared_code_block",
        access_code_dialog_uses_the_shared_block,
    ),
    (
        "pagesb_pairing_dialog_computer_tab_shows_the_shared_code_block",
        pairing_dialog_uses_the_shared_block,
    ),
    (
        "pagesb_render_add_dialog_keeps_its_content_inside_the_card_at_the_smallest_window",
        add_dialog_fits_at_the_smallest_window,
    ),
    (
        "pagesb_render_add_dialog_expired_without_a_copy_does_not_say_the_clipboard_was_cleared",
        add_dialog_expired_without_a_copy,
    ),
    (
        "pagesb_worker_hardware_line_ignores_the_coordinators_own_graphics_card",
        worker_hardware_ignores_the_coordinator,
    ),
    (
        "pagesb_worker_failed_claim_that_kept_the_code_keeps_the_link_in_the_field",
        worker_unspent_claim_keeps_the_link,
    ),
    (
        "pagesb_worker_claim_error_is_drawn_outside_the_status_card",
        worker_claim_error_is_drawn,
    ),
    (
        "pagesb_worker_unreachable_certificate_folder_is_drawn_outside_the_status_card",
        worker_join_problem_is_drawn,
    ),
    (
        "pagesb_local_restart_strip_survives_a_visit_to_a_remote_and_its_restart",
        local_strip_survives_remote_restart,
    ),
    (
        "pagesb_local_page_has_no_stale_strip_after_a_remote_changed_pairing",
        local_page_has_no_stale_strip,
    ),
    (
        "pagesb_remote_restart_goes_to_the_remote_and_never_to_this_computer",
        remote_restart_goes_to_the_remote,
    ),
    (
        "pagesb_worker_try_again_without_a_saved_coordinator_says_so_outside_the_card",
        worker_retry_shows_its_problem,
    ),
    (
        "pagesb_a_hidden_page_is_not_refreshed_until_it_is_shown",
        hidden_page_is_not_refreshed,
    ),
    (
        "pagesb_render_controls_show_the_saved_value_not_the_running_one",
        render_shows_saved_value,
    ),
    (
        "pagesb_render_note_appears_and_disappears_with_the_difference",
        render_note_follows_difference,
    ),
    (
        "pagesb_remote_settings_show_the_saved_switch_and_the_restart_note",
        remote_settings_show_saved,
    ),
    (
        "pagesb_the_restart_note_follows_the_difference_locally_and_remotely",
        restart_note_local_and_remote,
    ),
    (
        "pagesb_render_add_dialog_shows_the_name_the_coordinator_issued",
        add_dialog_shows_the_issued_name,
    ),
    (
        "pagesb_worker_mode_page_problem_is_drawn_outside_the_status_card",
        worker_problem_outside_card,
    ),
];

/// A running fake coordinator reporting `status`.
fn running(edit: impl FnOnce(&mut CoordinatorStatus)) -> Arc<FakeBackend> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let mut status = CoordinatorStatus::minimal("Garage", "0", 45, CoordinatorState::Running);
    edit(&mut status);
    backend.set_status(status);
    backend
}

/// Starts the one status feed for `window` on `active`: the pages are refreshed from it, and
/// only the page `ShellState.page` names gets a snapshot.
fn start_feed(window: &AppWindow, active: &ActiveBackend) {
    pages::wire_page_source(window);
    timer::start_feed(Duration::from_millis(200), active);
}

/// The Render computers page of a fresh window wired to `backend`, with the feed running.
fn render_page(backend: &Arc<FakeBackend>) -> Result<AppWindow, Finding> {
    let window = window(2)?;
    let active = ActiveBackend::new(backend.clone());
    render::wire(&window, &active);
    start_feed(&window, &active);
    pump(100);
    Ok(window)
}

/// The label of the masked link field of the shared code block, for the fake's link.
fn link_label() -> String {
    format!(
        "Pairing link with its code hidden: {}",
        mask_link("test-link")
    )
}

/// A running fake coordinator whose codes live three minutes.
fn coder() -> Arc<FakeBackend> {
    let backend = running(|_| {});
    backend.set_code_lifetime(180);
    backend
}

/// The text the shared block shows under the countdown while a code waits.
const PROMISE: &str = "The clipboard is cleared when the code expires.";

/// The Add a render computer dialog draws the shared code block (its link field exists
/// once) and the block's sentence about the clipboard comes from the Rust side. Fails if the
/// dialog goes back to a block of its own.
fn add_dialog_uses_the_shared_block() -> Result<(), Finding> {
    let backend = coder();
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the dialog waits for the computer", || {
        state.get_add_phase() == 1
    })?;
    pump(150);
    expect(
        labelled(&window, &link_label()).len() == 1,
        "the Add dialog does not show the shared code block's link field exactly once",
    )?;
    expect(
        state.get_add_clipboard_line() == PROMISE,
        "the Add dialog does not promise the clipboard clearing while the code waits",
    )
}

/// The Settings access code dialog draws the shared code block. Fails if the dialog goes
/// back to a block of its own.
fn access_code_dialog_uses_the_shared_block() -> Result<(), Finding> {
    let backend = coder();
    let window = window(5)?;
    let active = ActiveBackend::new(backend);
    settings::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_create_code(0, "".into());
    until("the access code dialog opens", || state.get_dialog() == 4)?;
    pump(150);
    expect(
        labelled(&window, &link_label()).len() == 1,
        "the access code dialog does not show the shared code block's link field exactly once",
    )?;
    expect(
        state.get_code_clipboard_line() == PROMISE,
        "the access code dialog does not promise the clipboard clearing while the code waits",
    )
}

/// The pairing dialog's computer tab draws the shared code block. Fails if the tab goes
/// back to a block of its own.
fn pairing_dialog_uses_the_shared_block() -> Result<(), Finding> {
    let backend = coder();
    let window = window(0)?;
    let active = ActiveBackend::new(backend);
    pair::wire(&window, &active);
    let state = window.global::<PairState>();
    state.invoke_open_requested(1);
    until("the pairing dialog waits for the computer", || {
        state.get_phase() == 1
    })?;
    pump(150);
    expect(
        labelled(&window, &link_label()).len() == 1,
        "the pairing dialog does not show the shared code block's link field exactly once",
    )?;
    expect(
        state.get_clipboard_line() == PROMISE,
        "the pairing dialog does not promise the clipboard clearing while the code waits",
    )
}

/// The Render computers page (the own lane's switch, the Add dialog's code request, its
/// ticks and its close) calls only `capabilities()`, `status()` and `events()` on the UI thread;
/// the commands (`issue_token`, `apply_settings`, `cancel_token`) run on helper threads. The
/// recording backend notes the thread of every call. Fails if the page calls any other method on
/// the UI thread, or if the check stops seeing the helper threads (then it proves nothing).
fn render_ui_thread_calls_only_reads() -> Result<(), Finding> {
    let backend = Arc::new(RecordingBackend::new(CoordinatorState::Running));
    backend.fake().set_code_lifetime(180);
    backend.fake().set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        45,
        CoordinatorState::Running,
    ));
    let window = window(2)?;
    let active = ActiveBackend::new(backend.clone());
    render::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the dialog waits for the computer", || {
        state.get_add_phase() == 1
    })?;
    state.invoke_set_enabled(true);
    let ran = |method: &str| backend.seen().iter().any(|(called, _)| *called == method);
    until("the own lane's change reached the coordinator", || {
        ran("apply_settings")
    })?;
    state.invoke_add_close();
    until("the code was cancelled", || ran("cancel_token"))?;
    let ui = std::thread::current().id();
    let seen = backend.seen();
    let wrong: Vec<&str> = seen
        .iter()
        .filter(|(method, thread)| {
            *thread == ui && !["capabilities", "status", "events"].contains(method)
        })
        .map(|(method, _)| *method)
        .collect();
    expect(
        wrong.is_empty(),
        &format!("the UI thread called more than capabilities, status and events: {wrong:?}"),
    )?;
    for command in ["issue_token", "apply_settings", "cancel_token"] {
        expect(
            seen.iter()
                .any(|(method, thread)| *method == command && *thread != ui),
            &format!("{command} did not run on a helper thread"),
        )?;
    }
    expect(
        seen.iter()
            .any(|(method, thread)| *method == "status" && *thread == ui),
        "the recording saw no status read on the UI thread, so it proves nothing",
    )
}

/// True when `inner` lies inside `outer` (half a pixel of slack for rounding).
fn inside(outer: &ElementHandle, inner: &ElementHandle) -> bool {
    let (o, i) = (outer.absolute_position(), inner.absolute_position());
    let (os, is) = (outer.size(), inner.size());
    i.x >= o.x - 0.5
        && i.y >= o.y - 0.5
        && i.x + is.width <= o.x + os.width + 0.5
        && i.y + is.height <= o.y + os.height + 0.5
}

/// At the smallest window the card of the Add dialog is inside the window and holds its
/// link field, its copy button and its Close button (the card was 430 px wide while the content
/// wanted about 439). Fails if the content is wider than the card again.
fn add_dialog_fits_at_the_smallest_window() -> Result<(), Finding> {
    let backend = coder();
    let window = render_page(&backend)?;
    screenshot::set_window_size(window.window(), (640, 480), super::SCALE);
    pump(250);
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the dialog waits for the computer", || {
        state.get_add_phase() == 1
    })?;
    pump(250);
    // The page has a button of the same name; the card is the largest of the elements.
    let card = labelled(&window, "Add a render computer")
        .into_iter()
        .max_by(|a, b| {
            let area = |e: &ElementHandle| e.size().width * e.size().height;
            area(a).total_cmp(&area(b))
        })
        .ok_or_else(|| Finding::simple("pages", "the Add dialog's card is not on screen"))?;
    let at = card.absolute_position();
    let size = card.size();
    expect(
        at.x >= 0.0 && at.y >= 0.0 && at.x + size.width <= 640.5 && at.y + size.height <= 480.5,
        "the card of the Add dialog is not inside the smallest window",
    )?;
    for label in [link_label().as_str(), "Copy pairing link", "Close"] {
        let found = labelled(&window, label);
        expect(
            found.iter().any(|element| inside(&card, element)),
            &format!("{label} is missing or sticks out of the card of the Add dialog"),
        )?;
    }
    Ok(())
}

/// A code that ran out with nothing copied does not say the clipboard was cleared. The
/// fake's codes live 0 seconds, so the first look ends it. Fails if the sentence is "cleared"
/// without a copy.
fn add_dialog_expired_without_a_copy() -> Result<(), Finding> {
    let backend = running(|_| {});
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the code ran out", || state.get_add_phase() == 3)?;
    expect(
        state.get_add_clipboard_line() == "Nothing was copied.",
        "an expired code with no copy does not say that nothing was copied",
    )
}

/// A page that is not shown is not handed a snapshot: the note appears only after the page
/// is shown.
fn hidden_page_is_not_refreshed() -> Result<(), Finding> {
    let backend = running(|_| {});
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    window.global::<ShellState>().set_page(0);
    backend.set_status(CoordinatorStatus {
        settings_differ: vec![SettingField::RenderMode],
        ..CoordinatorStatus::minimal("Garage", "0", 45, CoordinatorState::Running)
    });
    pump(1000);
    expect(
        state.get_restart_note().is_empty(),
        "a hidden page was refreshed",
    )?;
    window.global::<ShellState>().set_page(2);
    let _ = timer::refresh_now();
    until("the shown page is refreshed", || {
        !state.get_restart_note().is_empty()
    })
}

/// The own lane's control shows the saved switch while the running coordinator still has the
/// old one, so a refresh never flips it back to what runs.
fn render_shows_saved_value() -> Result<(), Finding> {
    let backend = running(|status| {
        status.own_render.enabled = false;
        status.saved_settings = Some(SettingsPatch {
            render_enabled: Some(true),
            ..SettingsPatch::default()
        });
        status.settings_differ = vec![SettingField::RenderEnabled];
    });
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    until("the control shows the saved value", || {
        state.get_own_enabled()
    })?;
    pump(1200);
    expect(
        state.get_own_enabled(),
        "a refresh put the control back to the running value",
    )
}

/// The note names what waits and is empty once saved and running agree again.
fn render_note_follows_difference() -> Result<(), Finding> {
    let backend = running(|status| {
        status.settings_differ = vec![SettingField::RenderMode];
    });
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    // The first snapshot of the feed arrives from its helper thread through the event loop.
    until("the note names the waiting setting", || {
        state.get_restart_note().contains("Render mode")
    })?;
    backend.set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        45,
        CoordinatorState::Running,
    ));
    until("the note goes away", || state.get_restart_note().is_empty())?;
    expect(state.get_restart_note().is_empty(), "the note stayed")
}

/// A remote coordinator's switch shows its saved value, and the restart strip appears and goes
/// with the difference.
fn remote_settings_show_saved() -> Result<(), Finding> {
    let backend = running(|status| {
        status.remote_admin_enabled = true;
        status.saved_settings = Some(SettingsPatch {
            allow_pairing: Some(false),
            ..SettingsPatch::default()
        });
        status.settings_differ = vec![SettingField::AllowPairing];
    });
    let window = window(5)?;
    window.global::<ShellState>().set_remote(true);
    let active = ActiveBackend::new(backend.clone());
    settings::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_page_opened();
    until("the restart strip appears", || state.get_restart_needed())?;
    expect(
        !state.get_remote_allow_pairing(),
        "the switch shows the running value, not the saved one",
    )?;
    backend.set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        45,
        CoordinatorState::Running,
    ));
    state.invoke_page_opened();
    until("the restart strip goes away", || {
        !state.get_restart_needed()
    })
}

/// The restart note appears and goes with the difference, for the
/// coordinator on this computer and for a remote one. Fails when either page keeps or drops it.
fn restart_note_local_and_remote() -> Result<(), Finding> {
    render_note_follows_difference()?;
    remote_settings_show_saved()
}

/// The dialog asks for the base name and shows the name the coordinator answers (numbered
/// when the name was in use), never a name numbered a second time by the window.
fn add_dialog_shows_the_issued_name() -> Result<(), Finding> {
    let backend = running(|_| {});
    backend.number_issued_names(Some(2));
    let window = render_page(&backend)?;
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the dialog shows the issued name", || {
        state.get_add_name() == "Render computer 2"
    })?;
    expect(
        backend
            .calls()
            .iter()
            .any(|call| call == "issue_token:Worker:Render computer"),
        "the window asked for a name that is not the plain base name",
    )
}

/// The Help another coordinator page, wired, with the feed running.
fn worker_page() -> Result<AppWindow, Finding> {
    let window = window(7)?;
    let active = ActiveBackend::new(running(|_| {}));
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    Ok(window)
}

/// Checks that `reason` is the page's problem, drawn although no join runs, and that the page
/// is not busy and shows no status card of a join.
fn expect_page_problem(window: &AppWindow, reason: &str) -> Result<(), Finding> {
    let state = window.global::<WorkerModeState>();
    until("the page problem is set", || {
        state.get_page_error() == reason
    })?;
    pump(200);
    expect(
        !state.get_busy(),
        "the page is still busy after the problem",
    )?;
    expect(state.get_phase() == 0, "a join is shown although none runs")?;
    expect(
        !labelled(window, &format!("Problem: {reason}")).is_empty(),
        "the problem is not drawn outside the status card",
    )
}

/// A claim that failed (a used or expired link, an unreachable coordinator) shows its
/// problem and the code is reported spent. The claim's outcome is injected, so no coordinator
/// is needed.
fn worker_claim_error_is_drawn() -> Result<(), Finding> {
    let window = worker_page()?;
    worker_mode::show_claim_failed(true, "That link was used already. Make a new one.");
    expect_page_problem(&window, "That link was used already. Make a new one.")
}

/// The hardware line of the Help another coordinator page names what this computer
/// renders on (the join says so itself), never the graphics card the coordinator of this
/// computer reports. With no join it says only the threads.
fn worker_hardware_ignores_the_coordinator() -> Result<(), Finding> {
    let backend = running(|status| {
        "Coordinator GPU".clone_into(&mut status.own_render.hardware);
    });
    let window = window(7)?;
    let active = ActiveBackend::new(backend);
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    pump(600);
    let hardware = window.global::<WorkerModeState>().get_hardware();
    expect(
        !hardware.contains("Coordinator GPU"),
        "the hardware line shows the coordinator's graphics card",
    )?;
    expect(
        hardware.ends_with("threads on this computer"),
        "the hardware line is not the threads of this computer",
    )
}

/// A claim that failed before the code was redeemed keeps the link in the
/// field (the owner can press Connect again); one that used the code up forgets it.
fn worker_unspent_claim_keeps_the_link() -> Result<(), Finding> {
    let window = worker_page()?;
    let state = window.global::<WorkerModeState>();
    state.set_link_text("GW1-link-of-this-check".into());
    worker_mode::show_claim_failed(false, "The coordinator cannot be reached.");
    until("the problem is set", || {
        state.get_page_error() == "The coordinator cannot be reached."
    })?;
    expect(
        state.get_link_text() == "GW1-link-of-this-check",
        "a claim that did not use the code cleared the link",
    )?;
    worker_mode::show_claim_failed(true, "The connection could not be saved.");
    until("the link is forgotten", || state.get_link_text().is_empty())
}

/// A certificate folder that cannot be used when the join starts shows its problem.
fn worker_join_problem_is_drawn() -> Result<(), Finding> {
    let window = worker_page()?;
    worker_mode::show_join_check_failed("The certificate folder is gone.");
    expect_page_problem(&window, "The certificate folder is gone.")
}

/// A local coordinator whose start values differ in the port from the saved settings, so its
/// restart strip names Ports.
fn local_with_a_port_waiting() -> Result<Arc<FakeBackend>, Finding> {
    let backend = running(|_| {});
    let mut started = pleochroma_worker::settings::current();
    started.viewer_port = Some(9999);
    let values = StartValues::of_settings(&started, std::path::Path::new(""))
        .ok_or_else(|| Finding::simple("pages", "the test settings cannot start a coordinator"))?;
    backend.set_start_values(Some(values));
    Ok(backend)
}

/// Scenario A: the port was changed here, then a remote is shown and its Restart is
/// pressed, then this computer is shown again. The strip still names Ports and this computer's
/// coordinator never got the restart.
fn local_strip_survives_remote_restart() -> Result<(), Finding> {
    let local = local_with_a_port_waiting()?;
    let remote = running(|_| {});
    let window = window(5)?;
    let active = ActiveBackend::new(local.clone());
    settings::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_page_opened();
    until("the strip names Ports", || {
        state.get_restart_needed() && state.get_restart_note().contains("Ports")
    })?;
    window.global::<ShellState>().set_remote(true);
    active.set(remote.clone());
    state.invoke_restart_now();
    state.invoke_page_opened();
    until("the remote shows no strip", || !state.get_restart_needed())?;
    until("the remote got its restart", || {
        remote.calls().iter().any(|call| call == "restart")
    })?;
    window.global::<ShellState>().set_remote(false);
    active.set(local.clone());
    state.invoke_page_opened();
    until("the strip names Ports again", || {
        state.get_restart_needed() && state.get_restart_note().contains("Ports")
    })?;
    expect(
        state.get_restart_needed(),
        "the remote's Restart cleared this computer's strip",
    )?;
    expect(
        !local.calls().iter().any(|call| call == "restart"),
        "the remote's Restart reached this computer's coordinator",
    )
}

/// Scenario B: a remote administrator switched pairing off through the coordinator's own
/// live switch. Its status shows the new value and no difference, so this computer's
/// page shows no strip that would say a restart is needed.
fn local_page_has_no_stale_strip() -> Result<(), Finding> {
    let backend = running(|status| status.allow_pairing = false);
    let window = window(5)?;
    let active = ActiveBackend::new(backend);
    settings::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_page_opened();
    pump(600);
    expect(
        !state.get_restart_needed() && state.get_restart_note().is_empty(),
        "a stale strip is shown after pairing was switched off live",
    )
}

/// The Restart of a remote coordinator's settings goes to that remote, once.
fn remote_restart_goes_to_the_remote() -> Result<(), Finding> {
    let remote = running(|_| {});
    let window = window(5)?;
    window.global::<ShellState>().set_remote(true);
    let active = ActiveBackend::new(remote.clone());
    settings::wire(&window, &active);
    start_feed(&window, &active);
    window.global::<SettingsState>().invoke_restart_now();
    until("the remote got its restart", || {
        remote
            .calls()
            .iter()
            .filter(|call| *call == "restart")
            .count()
            == 1
    })
}

/// Try again with no coordinator saved ends in a problem that is drawn
/// although no join runs (the page never shows a button that does nothing).
fn worker_retry_shows_its_problem() -> Result<(), Finding> {
    let backend = running(|_| {});
    let window = window(7)?;
    let active = ActiveBackend::new(backend);
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<WorkerModeState>();
    state.invoke_retry();
    until("the problem of Try again is set", || {
        state
            .get_page_error()
            .contains("No coordinator is saved yet")
    })?;
    pump(200);
    expect(
        !labelled(&window, &format!("Problem: {}", state.get_page_error())).is_empty(),
        "the problem of Try again is not drawn",
    )
}

/// The page's own problem has its own label and does not need a running connection; the join's
/// problem lives in the status card.
fn worker_problem_outside_card() -> Result<(), Finding> {
    let backend = running(|_| {});
    let window = window(7)?;
    let active = ActiveBackend::new(backend);
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<WorkerModeState>();
    state.set_page_error("The certificate folder is gone.".into());
    pump(200);
    expect(
        !labelled(&window, "Problem: The certificate folder is gone.").is_empty(),
        "the page problem is not shown while nothing runs",
    )?;
    // The clock writes the connection's problem only; it must not wipe the page's.
    pump(1200);
    expect(
        state.get_page_error() == "The certificate folder is gone."
            && !labelled(&window, "Problem: The certificate folder is gone.").is_empty(),
        "a tick of the clock wiped the page problem",
    )
}
