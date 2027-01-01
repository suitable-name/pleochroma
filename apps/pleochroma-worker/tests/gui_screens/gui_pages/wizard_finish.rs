//! What the window opens right after a finished wizard. The wizard's write is replaced
//! by a writer that answers `Ok` (`wire_with`), so no coordinator folder is touched; the finish
//! button, the helper thread and the answer through the event loop are the real ones.

use crate::gui_parts::{expect, until, window};
use pleochroma_worker::gui::{
    app::{AddState, AppWindow, PairState, ShellState, WizardState},
    pages::wizard,
};
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc, sync::Arc};
use uiprobe::prelude::*;

/// What the wizard of a window was asked to do after the finish button.
struct Finished {
    window: AppWindow,
    /// How many times the pairing dialog was asked for.
    pairing: Rc<Cell<u32>>,
}

/// An open wizard on `mode` (0: a coordinator here, 1: monitor) and `network` (0: devices on
/// the network, 1: this computer only), finished with a writer that answers `write`. The
/// coordinator reports Running and reachable by a phone.
fn finish(mode: i32, network: i32, write: Result<(), String>) -> Result<Finished, Finding> {
    let window = window(0)?;
    wizard::wire_with(&window, Arc::new(move |_| write.clone()));
    let pairing = Rc::new(Cell::new(0_u32));
    window.global::<PairState>().on_open_requested({
        let pairing = pairing.clone();
        move |_| pairing.set(pairing.get() + 1)
    });
    let shell = window.global::<ShellState>();
    shell.set_running(true);
    shell.set_can_pair(true);
    let state = window.global::<WizardState>();
    state.set_mode(mode);
    state.set_network(network);
    state.set_open(true);
    pump(100);
    state.invoke_finished();
    // The write answers from its helper thread through the event loop.
    until("the finish write answers", || !state.get_working())?;
    // The pairing dialog waits for its own timer.
    pump(1000);
    Ok(Finished { window, pairing })
}

/// "Monitor or manage others" ends in the Add a coordinator dialog, and not in the pairing
/// dialog (this computer runs no coordinator).
pub fn monitor_opens_the_add_dialog() -> Result<(), Finding> {
    let done = finish(1, 0, Ok(()))?;
    expect(
        !done.window.global::<WizardState>().get_open(),
        "the wizard stayed open after it finished",
    )?;
    expect(
        done.window.global::<AddState>().get_open(),
        "finishing the wizard in monitor mode did not open Add a coordinator",
    )?;
    expect(
        done.pairing.get() == 0,
        "monitor mode opened the pairing dialog",
    )
}

/// A coordinator run here that phones can reach ends in the pairing dialog, and not in the Add
/// dialog.
pub fn here_opens_the_pairing_dialog() -> Result<(), Finding> {
    let done = finish(0, 0, Ok(()))?;
    expect(
        done.pairing.get() == 1,
        "finishing the wizard with a coordinator here did not open the pairing dialog once",
    )?;
    expect(
        !done.window.global::<AddState>().get_open(),
        "a coordinator run here opened Add a coordinator",
    )
}

/// A coordinator only this computer may reach has no phone to pair: nothing opens.
pub fn this_computer_only_opens_nothing() -> Result<(), Finding> {
    let done = finish(0, 1, Ok(()))?;
    expect(
        done.pairing.get() == 0,
        "a pairing dialog opened with no phone able to connect",
    )?;
    expect(
        !done.window.global::<AddState>().get_open(),
        "Add a coordinator opened for a coordinator run here",
    )
}

/// A failed write keeps the wizard open with the reason and opens nothing.
pub fn a_failed_write_opens_nothing() -> Result<(), Finding> {
    let done = finish(1, 0, Err("The settings could not be written.".to_owned()))?;
    let state = done.window.global::<WizardState>();
    expect(state.get_open(), "a failed write closed the wizard")?;
    expect(
        state.get_error().as_str() == "The settings could not be written.",
        "a failed write did not say why",
    )?;
    expect(
        !done.window.global::<AddState>().get_open(),
        "a failed write opened Add a coordinator",
    )
}
