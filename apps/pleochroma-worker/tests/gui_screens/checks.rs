//! Window checks of the whole-window overlays and the first-run wizard: the texts they show, which
//! problem shows where, that the shell behind them cannot be operated, and that "Add a
//! coordinator" never shows a pairing code in clear text. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- overlay_ wizard_ add_`).
//!
//! They assert properties and texts through the harness, never pixels.

use super::{
    dialogs::{add_coordinator_link, forget_dialog, pair_at, paste_link, wizard_at},
    gui_parts::{Check, expect, labelled, until, window},
    model, pages,
};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use pleochroma_worker::{
    gui::{
        add_coordinator::other_overlay_open,
        app::{
            AddState, AppWindow, LogRow, LogState, OverlayProbe, PairState, ShellState,
            SwitcherState, ToolsState, WizardState,
        },
        pages::wizard::{apply_folder_pick, apply_library_pick, open as open_wizard},
    },
    test_support::TempDir,
};
use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, WindowEvent},
};
use std::{cell::Cell, rc::Rc};
use uiprobe::prelude::*;

/// The sentence of the monitor page of the wizard (the words of the help card of "Add a
/// coordinator").
const MONITOR_NOTE: &str = "On the other coordinator: Settings → Security → Remote administration → Create code. Choose monitor or administrator access, then paste the pairing link here.";

/// What the old sentence said: the viewer-code place, which "Add a coordinator" refuses.
const OLD_MONITOR_NOTE: &str = "On the other computer, open Connect a computer to get a pairing link. Paste it here to connect.";

/// A problem of the last "Add a coordinator".
const FINISH_PROBLEM: &str = "The settings folder cannot be written.";

/// A problem of the last picked folder.
const PICK_PROBLEM: &str = "This folder has no pki folder, so it is not a coordinator folder. Pick the folder that contains it.";

/// Every check, in the order it runs.
pub const CHECKS: [Check; 11] = [
    ("overlay_traps_tab_inside_each_overlay", overlay_traps_tab),
    (
        "overlay_escape_closes_after_a_tab_cycle",
        overlay_escape_after_cycle,
    ),
    ("overlay_swallows_the_wheel", overlay_swallows_wheel),
    (
        "wizard_pick_callbacks_set_the_pick_error",
        pick_callbacks_set_the_pick_error,
    ),
    (
        "wizard_monitor_page_names_where_codes_are_made",
        monitor_note,
    ),
    (
        "wizard_monitor_page_shows_the_finish_problem",
        monitor_error,
    ),
    (
        "wizard_library_problem_stays_on_the_library_step",
        pick_error_scope,
    ),
    (
        "overlay_keeps_the_keyboard_off_the_shell",
        overlay_confines_keys,
    ),
    (
        "overlay_every_kind_marks_the_shell_modal",
        overlay_marks_modal,
    ),
    ("overlay_never_stacks_on_another", overlays_do_not_stack),
    ("add_link_field_never_shows_the_code", add_link_masked),
];

/// The window opened on an overlay by `open`, with the Tools page behind it.
fn covered(open: fn(&AppWindow)) -> Result<AppWindow, Finding> {
    let window = window(0)?;
    open(&window);
    pages::tools(&window);
    pump(300);
    Ok(window)
}

fn show_wizard(window: &AppWindow) {
    wizard_at(window, 0, 0);
}

fn open_pair(window: &AppWindow) {
    pair_at(window, 0, 1);
}

/// What opens an overlay on a window.
type Opener = fn(&AppWindow);

/// What opens an overlay at a step or phase: the window, the mode and the step.
type OpenerAt = fn(&AppWindow, i32, i32);

/// Every overlay: its name and what opens it.
fn overlays() -> [(&'static str, Opener); 4] {
    [
        ("the wizard", show_wizard),
        ("the pairing dialog", open_pair),
        ("Add a coordinator", add_coordinator_link),
        ("the forget confirmation", forget_dialog),
    ]
}

/// Counts every action of the shell and of the Tools page behind an overlay.
fn count_actions_behind(window: &AppWindow) -> Rc<Cell<u32>> {
    let hits = Rc::new(Cell::new(0_u32));
    let hit = |hits: &Rc<Cell<u32>>| {
        let hits = Rc::clone(hits);
        move || hits.set(hits.get() + 1)
    };
    let shell = window.global::<ShellState>();
    shell.on_stop_start(hit(&hits));
    shell.on_disconnect(hit(&hits));
    shell.on_quit(hit(&hits));
    shell.on_open_data_folder(hit(&hits));
    let tools = window.global::<ToolsState>();
    tools.on_browse_scene(hit(&hits));
    tools.on_browse_out(hit(&hits));
    tools.on_start_render(hit(&hits));
    tools.on_cancel_render(hit(&hits));
    tools.on_open_picture(hit(&hits));
    tools.on_show_folder(hit(&hits));
    tools.on_copy_command(hit(&hits));
    hits
}

/// A pairing link of a coordinator with a real token.
fn admin_link() -> String {
    PairingLink::new(
        PeerRole::Admin,
        "Garage",
        vec!["192.168.178.40:7878".parse().expect("an address")],
        7879,
        "GW1-abcDEF0123456789",
    )
    .build()
    .expect("a link")
}

/// Presses and releases the key with `text`.
pub fn press(window: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    pump(30);
}

/// The monitor page sends the user to the place that makes a monitor or administrator
/// code, not to "Connect a computer" (which makes phone codes the dialog refuses).
fn monitor_note() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 5, 1);
    pump(300);
    expect(
        !labelled(&window, MONITOR_NOTE).is_empty(),
        "the monitor page does not name Settings, Security, Remote administration, Create code",
    )?;
    expect(
        labelled(&window, OLD_MONITOR_NOTE).is_empty(),
        "the monitor page still sends the user to Connect a computer",
    )
}

/// The monitor "Done" page shows why it stayed open, once.
fn monitor_error() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 5, 1);
    pump(300);
    expect(
        labelled(&window, FINISH_PROBLEM).is_empty(),
        "a problem is shown before there is one",
    )?;
    window
        .global::<WizardState>()
        .set_error(FINISH_PROBLEM.into());
    pump(300);
    expect(
        labelled(&window, FINISH_PROBLEM).len() == 1,
        "the monitor page does not show the problem of the last try exactly once",
    )?;
    let local = window_at_done_here()?;
    local
        .global::<WizardState>()
        .set_error(FINISH_PROBLEM.into());
    pump(300);
    expect(
        labelled(&local, FINISH_PROBLEM).len() == 1,
        "the coordinator page shows the problem of the last try not exactly once",
    )
}

/// A window on the last wizard step of a coordinator run here.
fn window_at_done_here() -> Result<AppWindow, Finding> {
    let window = window(0)?;
    wizard_at(&window, 5, 0);
    pump(300);
    Ok(window)
}

/// The problem of a picked path belongs to the Library step. Another choice there
/// clears it, and the last step shows only its own problem.
fn pick_error_scope() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 2, 0);
    let state = window.global::<WizardState>();
    state.set_library_kind(2);
    state.set_pick_error(PICK_PROBLEM.into());
    pump(300);
    expect(
        !labelled(&window, PICK_PROBLEM).is_empty(),
        "the Library step does not show the problem of the picked folder",
    )?;
    state.set_error(FINISH_PROBLEM.into());
    pump(300);
    expect(
        labelled(&window, FINISH_PROBLEM).is_empty(),
        "the Library step shows the problem of the last step",
    )?;
    state.set_error(SharedString::new());
    state.invoke_select_library(1);
    pump(300);
    expect(
        state.get_pick_error().is_empty() && labelled(&window, PICK_PROBLEM).is_empty(),
        "another library choice did not clear the problem of the picked folder",
    )?;
    expect(
        state.get_library_kind() == 1,
        "select-library did not pick the kind",
    )?;
    // A problem that is still set does not show on the last step.
    state.set_pick_error(PICK_PROBLEM.into());
    state.set_step(5);
    pump(300);
    expect(
        labelled(&window, PICK_PROBLEM).is_empty(),
        "the Ready to start page shows the problem of a picked path",
    )
}

/// While an overlay is open no key can reach the controls of the shell behind it.
fn overlay_confines_keys() -> Result<(), Finding> {
    let window = window(0)?;
    let starts = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&starts);
    window
        .global::<ShellState>()
        .on_stop_start(move || counted.set(counted.get() + 1));
    wizard_at(&window, 0, 0);
    pump(300);
    expect(
        window.global::<ShellState>().get_modal_open(),
        "the shell does not know an overlay is open",
    )?;
    for _ in 0..10 {
        press(&window, Key::Backtab);
        press(&window, " ");
    }
    expect(
        starts.get() == 0,
        "Shift+Tab and Space from the wizard reached Stop or Start of the shell",
    )?;
    window.global::<WizardState>().set_open(false);
    pump(300);
    expect(
        !window.global::<ShellState>().get_modal_open(),
        "the shell stays disabled after the overlay closed",
    )
}

/// With each overlay open, many Tab and Shift+Tab presses, each followed by Space (which
/// would press whatever has the focus), never act on the shell or the page behind it.
fn overlay_traps_tab() -> Result<(), Finding> {
    for (kind, open) in overlays() {
        for (key, forward) in [(Key::Tab, true), (Key::Backtab, false)] {
            let window = covered(open)?;
            let hits = count_actions_behind(&window);
            let mut reopened = 0_u32;
            for _ in 0..30 {
                press(&window, key);
                press(&window, " ");
                if !window.global::<ShellState>().get_modal_open() {
                    // The press closed the dialog on its own button; open it again.
                    reopened += 1;
                    open(&window);
                    pages::tools(&window);
                    pump(300);
                }
            }
            expect(
                hits.get() == 0,
                &format!("a key pressed with {kind} open acted on the shell or the page behind"),
            )?;
            expect(
                window.global::<ShellState>().get_page() == 8,
                &format!("a key pressed with {kind} open changed the page behind it"),
            )?;
            // The positive proof: the focus goes round inside the overlay (Tab comes to the end
            // sentinel and wraps; Shift+Tab turns at the first stop) and never reaches the
            // sentinel in front of it. It is taken with the key alone: Space above presses what
            // has the focus, and in the wizard that is Next or Back, which rebuild the step
            // before the focus can get round.
            for _ in 0..40 {
                press(&window, key);
            }
            let probe = window.global::<OverlayProbe>();
            expect(
                probe.get_escapes() == 0,
                &format!("the focus left {kind} backwards"),
            )?;
            let went_round = if forward {
                probe.get_wraps()
            } else {
                probe.get_turns()
            };
            expect(
                went_round >= 1,
                &format!(
                    "the focus never went round inside {kind} with {}, so the trap was not \
                     exercised (wraps {}, turns {}, reopened {reopened} times)",
                    if forward { "Tab" } else { "Shift+Tab" },
                    probe.get_wraps(),
                    probe.get_turns(),
                ),
            )?;
        }
    }
    Ok(())
}

/// Escape still closes an overlay after a full Tab cycle.
fn overlay_escape_after_cycle() -> Result<(), Finding> {
    // Add and the pairing dialog ask to close through their own callback, each counted on its own.
    let add_closes = Rc::new(Cell::new(0_u32));
    let pair_closes = Rc::new(Cell::new(0_u32));
    let window = covered(add_coordinator_link)?;
    let counted = Rc::clone(&add_closes);
    window
        .global::<AddState>()
        .on_close_requested(move || counted.set(counted.get() + 1));
    expect(
        window.global::<AddState>().get_open(),
        "Add a coordinator is not open",
    )?;
    let before = add_closes.get();
    tab_cycle_then_escape(&window);
    expect(
        add_closes.get() == before + 1,
        "Escape did not ask Add a coordinator to close after a full Tab cycle",
    )?;

    let window = covered(open_pair)?;
    let counted = Rc::clone(&pair_closes);
    window
        .global::<PairState>()
        .on_close_requested(move || counted.set(counted.get() + 1));
    expect(
        window.global::<PairState>().get_open(),
        "the pairing dialog is not open",
    )?;
    let before = pair_closes.get();
    tab_cycle_then_escape(&window);
    expect(
        pair_closes.get() == before + 1,
        "Escape did not ask the pairing dialog to close after a full Tab cycle",
    )?;

    // The forget confirmation closes itself.
    let window = covered(forget_dialog)?;
    expect(
        window.global::<SwitcherState>().get_forget_open(),
        "the forget confirmation is not open",
    )?;
    tab_cycle_then_escape(&window);
    expect(
        !window.global::<SwitcherState>().get_forget_open(),
        "Escape did not close the forget confirmation after a full Tab cycle",
    )
}

/// Twelve Tabs, then Escape.
fn tab_cycle_then_escape(window: &AppWindow) {
    for _ in 0..12 {
        press(window, Key::Tab);
    }
    press(window, Key::Escape);
}

/// A wheel turn over the backdrop does not scroll the page behind it.
fn overlay_swallows_wheel() -> Result<(), Finding> {
    let window = window(6)?;
    let log = window.global::<LogState>();
    log.set_loaded(true);
    log.set_rows(model(
        (0..300)
            .map(|n| LogRow {
                time: SharedString::from("14:00:00"),
                level: 2,
                message: format!("line {n}").into(),
            })
            .collect(),
    ));
    pump(300);
    expect(
        log.get_following(),
        "the log does not follow its newest line at the start",
    )?;
    let at = LogicalPosition::new(1100.0, 400.0);
    let wheel = |window: &AppWindow| {
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position: at });
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: at,
                delta_x: 0.0,
                delta_y: 400.0,
            });
        pump(300);
    };
    window.global::<PairState>().set_open(true);
    pump(300);
    wheel(&window);
    expect(
        log.get_following(),
        "a wheel turn over the backdrop scrolled the page behind the overlay",
    )?;
    window.global::<PairState>().set_open(false);
    pump(300);
    wheel(&window);
    expect(
        !log.get_following(),
        "the wheel does not scroll the log with no overlay open (the test cannot tell)",
    )
}

/// A failed pick sets the Library step's problem, never the finish problem; a good pick
/// clears the problem and takes the path.
fn pick_callbacks_set_the_pick_error() -> Result<(), Finding> {
    let window = window(0)?;
    let state = window.global::<WizardState>();
    // Opening the wizard looks the computer's name up on a helper thread; the field is
    // empty until the answer comes through the event loop, and then it is filled.
    open_wizard(&window);
    until(
        "the wizard's computer name is filled in after it opened",
        || !state.get_name().is_empty(),
    )?;
    state.set_error(FINISH_PROBLEM.into());
    let dir = TempDir::new("gui-wizard-pick");
    // Each check runs on a helper thread; its answer arrives through the event loop.
    apply_library_pick(&window, &dir.join("missing.sqlite"));
    until("a failed library pick sets pick-error", || {
        !state.get_pick_error().is_empty()
    })?;
    expect(
        state.get_error().as_str() == FINISH_PROBLEM,
        "a failed library pick changed the finish problem",
    )?;
    state.set_pick_error(SharedString::new());
    apply_folder_pick(&window, dir.path());
    until("a folder without pki sets pick-error", || {
        !state.get_pick_error().is_empty()
    })?;
    expect(
        state.get_error().as_str() == FINISH_PROBLEM,
        "a folder without pki changed the finish problem",
    )?;
    let library = pleochroma_worker::test_support::server::empty_library(&dir, "designs.sqlite");
    apply_library_pick(&window, &library);
    until(
        "a good library pick clears the problem and takes the path",
        || state.get_pick_error().is_empty() && !state.get_library_path().is_empty(),
    )?;
    std::fs::create_dir(dir.join("pki")).map_err(|e| Finding::simple("pick", e.to_string()))?;
    state.set_pick_error(PICK_PROBLEM.into());
    apply_folder_pick(&window, dir.path());
    until(
        "a good folder pick clears the problem and takes the path",
        || state.get_pick_error().is_empty() && !state.get_folder_path().is_empty(),
    )?;
    expect(
        state.get_error().as_str() == FINISH_PROBLEM,
        "a pick changed the finish problem",
    )
}

/// Every kind of overlay marks the shell as covered, and only while it is open.
fn overlay_marks_modal() -> Result<(), Finding> {
    let kinds: [(&str, OpenerAt); 2] = [("the pairing dialog", pair_at), ("the wizard", wizard_at)];
    for (kind, open) in kinds {
        let covered = window(0)?;
        open(&covered, 0, 1);
        pump(300);
        expect(
            covered.global::<ShellState>().get_modal_open(),
            &format!("{kind} does not mark the shell as covered"),
        )?;
    }
    let add = window(0)?;
    add_coordinator_link(&add);
    pump(300);
    expect(
        add.global::<ShellState>().get_modal_open(),
        "Add a coordinator does not mark the shell as covered",
    )?;
    add.global::<AddState>().set_open(false);
    pump(300);
    expect(
        !add.global::<ShellState>().get_modal_open(),
        "the shell is marked as covered with no overlay open",
    )?;
    let forget = window(0)?;
    forget_dialog(&forget);
    pump(300);
    expect(
        forget.global::<ShellState>().get_modal_open(),
        "the forget confirmation does not mark the shell as covered",
    )
}

/// The pairing dialog is not opened under another overlay.
fn overlays_do_not_stack() -> Result<(), Finding> {
    let window = window(0)?;
    expect(
        !other_overlay_open(&window),
        "an overlay is open in a fresh window",
    )?;
    add_coordinator_link(&window);
    expect(
        other_overlay_open(&window),
        "Add a coordinator is open and not seen as an overlay",
    )?;
    window.global::<AddState>().set_open(false);
    wizard_at(&window, 0, 0);
    expect(
        other_overlay_open(&window),
        "the wizard is open and not seen as an overlay",
    )
}

/// A pasted link that parses shows its masked form, never the code; text that is no link
/// is shown as typed.
fn add_link_masked() -> Result<(), Finding> {
    let window = window(0)?;
    add_coordinator_link(&window);
    let link = admin_link();
    paste_link(&window, &link);
    pump(150);
    let state = window.global::<AddState>();
    let shown = state.get_link().to_string();
    expect(
        !shown.contains("GW1-"),
        "the link field shows the code of the pasted link",
    )?;
    expect(
        shown.contains("192.168.178.40:7878"),
        "the masked link lost its address",
    )?;
    expect(state.get_link_ok(), "the pasted link was not accepted")?;
    paste_link(&window, "pleochroma://pa");
    expect(
        state.get_link().as_str() == "pleochroma://pa" && !state.get_link_ok(),
        "typing did not replace the pasted link",
    )
}
