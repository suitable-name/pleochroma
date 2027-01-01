//! Window checks of the shell: the shader-cache card's dismiss button, the top bar's "Run a
//! coordinator here" with its confirm dialog, and (`shell_checks/switching.rs`) the coordinator
//! switcher. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- shader_card_ run_here_ switcher_`)
//! and assert properties and texts through the real window, never pixels.

mod switching;

use super::{
    click,
    gui_parts::{Check, expect, labelled, window},
};
use pleochroma_net::admin::status::{ShaderCacheState, ShaderCacheStatus};
use pleochroma_worker::gui::{
    app::{AppWindow, RunHereState, ShaderCardState, ShellState},
    shader_cache::{self, CardTracker},
    shell::{self, RunHereActions, RunHereStep},
};
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc, time::Instant};
use uiprobe::prelude::*;

/// The coordinator this computer helps in the dialog's sentence.
const HELPING: &str = "Garage server";

/// The label of the top-bar button that runs a coordinator here.
const RUN_HERE: &str = "Run a coordinator here";

/// The label of the dialog's confirm button.
const CONFIRM: &str = "Stop helping and run here";

/// The label of the shader card's dismiss button.
const DISMISS: &str = "Dismiss shader cache message";

/// The label of the shader card's progress line while 3 of 40 shaders are built.
const STEPS: &str = "Shader cache steps: 3 of 40";

/// The label of the confirm dialog itself.
const DIALOG: &str = "Run a coordinator on this computer";

/// Every check, in the order it runs.
pub const CHECKS: [Check; 7] = [
    (
        "switcher_first_list_loads_off_the_window_thread",
        switching::first_list_loads_off_the_window_thread,
    ),
    (
        "switcher_picking_the_shown_coordinator_drops_a_pending_open",
        switching::picking_the_shown_coordinator_drops_a_pending_open,
    ),
    (
        "shader_card_starts_over_at_a_real_coordinator_switch",
        switching::a_real_switch_starts_the_shader_card_over,
    ),
    (
        "shader_card_dismissal_lasts_for_that_build_only",
        card_dismissal,
    ),
    (
        "run_here_asks_first_while_a_join_is_active",
        run_here_asks_first,
    ),
    ("run_here_starts_directly_without_a_join", run_here_directly),
    (
        "run_here_swaps_the_start_button_by_runs_here",
        runs_here_swaps_buttons,
    ),
];

/// A build under way that compiles shaders fresh: 3 of 40.
const fn building() -> ShaderCacheStatus {
    ShaderCacheStatus {
        state: ShaderCacheState::Running,
        done: 3,
        total: 40,
        fresh: true,
    }
}

/// No build.
const fn idle() -> ShaderCacheStatus {
    ShaderCacheStatus {
        state: ShaderCacheState::Idle,
        done: 0,
        total: 0,
        fresh: false,
    }
}

/// Looks at `status` the way the shell does and says whether the card is up.
fn card_up(window: &AppWindow, tracker: &mut CardTracker, status: ShaderCacheStatus) -> bool {
    shader_cache::apply(window, tracker, status, "This computer", Instant::now());
    pump(150);
    window.global::<ShaderCardState>().get_visible()
}

/// Pressing dismiss hides the card for that build only; the next build shows it again.
fn card_dismissal() -> Result<(), Finding> {
    let window = window(0)?;
    let mut tracker = CardTracker::default();
    shader_cache::wire(&window, &tracker);

    expect(
        card_up(&window, &mut tracker, building()),
        "a fresh build does not put the card up",
    )?;
    expect(
        !labelled(&window, STEPS).is_empty(),
        "the Overview page does not show the card's progress",
    )?;
    press_labelled(&window, DISMISS)?;
    expect(
        !card_up(&window, &mut tracker, building()),
        "the card stays up after it was dismissed",
    )?;
    expect(
        labelled(&window, STEPS).is_empty(),
        "the Overview page still shows a dismissed card",
    )?;
    expect(
        !card_up(&window, &mut tracker, building()),
        "a dismissed card came back during the same build",
    )?;

    // The build ends and the next one starts: the card is up again.
    card_up(&window, &mut tracker, idle());
    expect(
        card_up(&window, &mut tracker, building()),
        "the dismissal outlived its build",
    )
}

/// What the "Run a coordinator here" actions did.
struct Counts {
    switched: Rc<Cell<u32>>,
    started: Rc<Cell<u32>>,
}

/// Wires the button and the dialog with `step`, counting what they start.
fn wired(window: &AppWindow, step: RunHereStep) -> Counts {
    let counts = Counts {
        switched: Rc::new(Cell::new(0)),
        started: Rc::new(Cell::new(0)),
    };
    let (switched, started) = (Rc::clone(&counts.switched), Rc::clone(&counts.started));
    shell::wire_run_here(
        window,
        RunHereActions {
            step: Box::new(move |_| (step, HELPING.to_owned())),
            switch: Box::new(move |_| switched.set(switched.get() + 1)),
            start: Box::new(move || started.set(started.get() + 1)),
        },
    );
    window.global::<ShellState>().set_runs_here(false);
    pump(300);
    counts
}

/// Clicks the control labelled `label`.
fn press_labelled(window: &AppWindow, label: &str) -> Result<(), Finding> {
    let found = labelled(window, label);
    let Some(control) = found.first() else {
        return Err(Finding::simple(
            "run-here",
            format!("the window has no control named {label}"),
        ));
    };
    let at = control.absolute_position();
    let size = control.size();
    click(window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    Ok(())
}

/// While a join is active the button opens the dialog and starts nothing;
/// only the dialog's confirmation switches; cancelling leaves everything as it was.
fn run_here_asks_first() -> Result<(), Finding> {
    let window = window(0)?;
    let counts = wired(&window, RunHereStep::AskFirst);
    let dialog = window.global::<RunHereState>();

    press_labelled(&window, RUN_HERE)?;
    expect(
        dialog.get_open(),
        "the button does not open the confirm dialog",
    )?;
    expect(
        !labelled(&window, DIALOG).is_empty(),
        "the confirm dialog is not on screen",
    )?;
    expect(
        dialog.get_helping().as_str() == HELPING,
        "the dialog does not name the coordinator this computer helps",
    )?;
    expect(
        counts.switched.get() == 0 && counts.started.get() == 0,
        "the button started something before the dialog was confirmed",
    )?;
    expect(
        window.global::<ShellState>().get_modal_open(),
        "the open dialog does not cover the shell",
    )?;

    press_labelled(&window, "Cancel")?;
    expect(!dialog.get_open(), "Cancel does not close the dialog")?;
    expect(
        counts.switched.get() == 0 && counts.started.get() == 0,
        "Cancel started something",
    )?;

    press_labelled(&window, RUN_HERE)?;
    press_labelled(&window, CONFIRM)?;
    expect(!dialog.get_open(), "confirming does not close the dialog")?;
    expect(
        counts.switched.get() == 1 && counts.started.get() == 0,
        "confirming did not switch this computer exactly once",
    )
}

/// With no join to end, the button acts at once and no dialog opens.
fn run_here_directly() -> Result<(), Finding> {
    for (step, switched, started) in [
        (RunHereStep::SwitchNow, 1, 0),
        (RunHereStep::AlreadyHere, 0, 1),
    ] {
        let window = window(0)?;
        let counts = wired(&window, step);
        press_labelled(&window, RUN_HERE)?;
        expect(
            !window.global::<RunHereState>().get_open(),
            "the dialog opened with no join to end",
        )?;
        expect(
            counts.switched.get() == switched && counts.started.get() == started,
            "the button did not act directly",
        )?;
    }
    Ok(())
}

/// `runs-here` decides whether the top bar offers Start or Stop, or "Run a coordinator
/// here" in its place.
fn runs_here_swaps_buttons() -> Result<(), Finding> {
    let window = window(0)?;
    let shell = window.global::<ShellState>();
    shell.set_running(false);
    shell.set_runs_here(true);
    pump(300);
    expect(
        !labelled(&window, "Start").is_empty() && labelled(&window, RUN_HERE).is_empty(),
        "a computer that runs a coordinator does not show Start alone",
    )?;
    shell.set_runs_here(false);
    pump(300);
    expect(
        labelled(&window, "Start").is_empty() && !labelled(&window, RUN_HERE).is_empty(),
        "a computer that runs none does not show Run a coordinator here instead of Start",
    )?;
    shell.set_running(true);
    pump(300);
    expect(
        labelled(&window, "Stop").is_empty(),
        "Stop shows on a computer that runs no coordinator",
    )
}
