//! The RADV shader workaround's UI: the one-time question and the Preferences "Graphics Driver"
//! section.
//!
//! Neither is reachable in a harness run by its normal route. The question appears when the GPU
//! adapter turns out to be Mesa's RADV driver and the user was never asked. The adapter watch of
//! `gui::radv_workaround` is off while the harness seams are active, so a harness run never
//! depends on the GPU of the machine it runs on. The Preferences section exists only in a build
//! that can use the workaround.
//! The states below raise both the way Rust would: `RadvWorkaroundModel.prompt_pending` with a
//! driver text, and `available`.
//!
//! The restart is faked: in the harness build `request_restart` only records the request
//! (`harness_support::take_radv_restart_request`), it never closes the window and never starts a
//! process.
//!
//! Proves:
//! * click-through states (every control pressed once): the question's four ways out and the
//!   Preferences switch and "Restart Now";
//! * the `radv_workaround_question` piece: "Not Now" stores nothing, "Don't Use It" stores
//!   `off`, "Restart With Workaround" stores `on` and asks for the restart, Escape is "Not Now".

use super::{
    super::{Piece, existing_install},
    overlay_states::{Base, DENY_UPDATE_CHECK, NONE, Scope, State, seen, state, to_mark},
    state_pieces,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, settle, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    PreferencesModel, RadvWorkaroundModel, harness_effects::judges::files::read_text,
    harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;

/// The driver text handed to the question, as Rust passes it (the adapter's driver string).
const DRIVER_TEXT: &str = "Mesa 26.2.5 (RADV)";

/// The settings key the answer is stored under.
const KEY: &str = "radv_scheduler_workaround";

/// The pieces of this file: the two click-through states and the question scenario.
pub fn pieces() -> Vec<Piece> {
    let mut all = state_pieces("radv-workaround", existing_install, radv_states);
    all.push(Piece::new(
        "radv_workaround_question",
        existing_install,
        question,
    ));
    all
}

fn radv_states() -> Vec<State> {
    vec![
        state(
            "RADV Shader Workaround question",
            Base::Startup,
            Scope::Component("ConfirmActionDialog"),
            NONE,
            |a| {
                to_mark(a, Control::named("Restart With Workaround"), |a| {
                    raise_question(a);
                    Ok(())
                })
            },
        ),
        state(
            "Preferences, graphics driver section",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            |a| {
                let restart = Control::named("Restart Now");
                to_mark(a, restart, |a| {
                    // The section sits between "Updates" and "Tutorials", below the card's fold.
                    a.ui().global::<RadvWorkaroundModel>().set_available(true);
                    a.ui().global::<PreferencesModel>().set_dialog_open(true);
                    pump(250);
                    driving::scroll_to(a, "PreferencesDialog", restart)?;
                    seen(a, restart)
                })
            },
        ),
    ]
}

/// Raises the question the way the adapter watch does.
fn raise_question(a: &HarnessApp) {
    let model = a.ui().global::<RadvWorkaroundModel>();
    model.set_driver_text(DRIVER_TEXT.into());
    model.set_prompt_pending(true);
    pump(250);
}

/// The settings file as the app last wrote it: `Ok("")` when there is none, an error when it
/// exists but cannot be read, so an unreadable file does not pass a "stores nothing" check as an
/// empty one.
fn read_settings() -> Result<String, String> {
    read_text(&harness_support::settings_path())
}

/// Whether the settings file is readable and does not hold the answer key.
fn stores_nothing() -> bool {
    read_settings().is_ok_and(|text| !text.contains(KEY))
}

/// Waits (real time, the persister's debounce is 600 ms) until the settings file holds `needle`.
fn file_holds(needle: &str) -> bool {
    wait_until(Duration::from_secs(8), || {
        read_settings().is_ok_and(|text| text.contains(needle))
    })
}

/// Lets the persister's 600 ms debounce elapse (mock time for the timer, real time for its
/// worker) so an unwanted write has landed before a "stores nothing" check reads the file.
fn let_persistence_settle() {
    pump(700);
    settle(700);
    pump(100);
}

/// Presses `label` in the question, which drives `callback`; the credit waits for the check of
/// what the press did. A button that cannot be pressed is a finding.
fn answer(ctx: &mut Ctx<'_>, label: &str, callback: &str) -> Option<Credit> {
    let button = Control::named(label).inside_component("ConfirmActionDialog");
    match driving::press(ctx.app, button) {
        Ok(credit) => Some(credit.drives(callback)),
        Err(why) => {
            ctx.expect(false, "coverage-reach", why);
            None
        }
    }
}

/// The question's four ways out, each checked for what it stores and what it asks for.
fn question(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RadvWorkaroundModel>();
    ctx.expect(
        model.get_available() == pleochroma_cut::gui::radv_workaround::USABLE,
        "radv-available",
        "the Graphics Driver section is offered where the workaround cannot work, or hidden \
         where it can",
    );

    if !not_now(ctx) {
        return;
    }
    escape(ctx);
    dont_use(ctx);
    restart_with_workaround(ctx);
    ctx.check_health("RADV Shader Workaround question");
}

/// Not Now: stores nothing, asks for nothing. `false` when the question never showed.
fn not_now(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RadvWorkaroundModel>();
    raise_question(ctx.app);
    let shown = ctx.app.main_view().has("Restart With Workaround");
    ctx.expect(
        shown,
        "radv-shown",
        "the question is not on screen after prompt_pending was raised",
    );
    if !shown {
        return false;
    }
    ctx.expect(
        ctx.app.main_view().has("Not Now") && ctx.app.main_view().has("Don't Use It"),
        "radv-buttons",
        "the question lacks its Not Now or Don't Use It button",
    );
    ctx.sweep_main_at_sizes("RADV Shader Workaround question");
    let credit = answer(ctx, "Not Now", "RadvWorkaroundModel.not_now");
    pump(300);
    let closed = !model.get_prompt_pending() && !ctx.app.main_view().has("Restart With Workaround");
    ctx.expect(
        closed,
        "radv-not-now-closes",
        "the question is still on screen after Not Now",
    );
    let_persistence_settle();
    let quiet = stores_nothing() && !model.get_enabled();
    ctx.expect(
        quiet,
        "radv-not-now-stores-nothing",
        "Not Now stored an answer (it must be asked again at the next start)",
    );
    let restarted = harness_support::take_radv_restart_request();
    ctx.expect(
        !restarted,
        "radv-not-now-no-restart",
        "Not Now asked for a restart",
    );
    if let Some(credit) = credit {
        credit.judge(closed && quiet && !restarted);
    }
    true
}

/// Escape is Not Now too.
fn escape(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RadvWorkaroundModel>();
    raise_question(ctx.app);
    ctx.press("Escape");
    pump(300);
    let_persistence_settle();
    ctx.expect(
        !model.get_prompt_pending() && stores_nothing(),
        "radv-escape",
        "Escape did not close the question without storing an answer",
    );
}

/// Don't Use It: stores off, never asks again, no restart.
fn dont_use(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RadvWorkaroundModel>();
    raise_question(ctx.app);
    let credit = answer(ctx, "Don't Use It", "RadvWorkaroundModel.dont_use");
    pump(300);
    let closed = !model.get_prompt_pending() && !model.get_enabled();
    ctx.expect(
        closed,
        "radv-dont-use-closes",
        "the question is still on screen, or the switch is on, after Don't Use It",
    );
    let stored = file_holds(&format!("{KEY} = \"off\""));
    ctx.expect(
        stored,
        "radv-dont-use-stores-off",
        format!("Don't Use It did not store `{KEY} = \"off\"` in the settings file"),
    );
    let restarted = harness_support::take_radv_restart_request();
    ctx.expect(
        !restarted,
        "radv-dont-use-no-restart",
        "Don't Use It asked for a restart",
    );
    if let Some(credit) = credit {
        credit.judge(closed && stored && !restarted);
    }
}

/// Restart With Workaround: stores on, asks for the restart (faked: only recorded).
fn restart_with_workaround(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RadvWorkaroundModel>();
    raise_question(ctx.app);
    let credit = answer(
        ctx,
        "Restart With Workaround",
        "RadvWorkaroundModel.restart_with_workaround",
    );
    pump(300);
    let closed = !model.get_prompt_pending() && model.get_enabled();
    ctx.expect(
        closed,
        "radv-restart-closes",
        "the question is still on screen, or the switch is off, after Restart With Workaround",
    );
    let stored = file_holds(&format!("{KEY} = \"on\""));
    ctx.expect(
        stored,
        "radv-restart-stores-on",
        format!("Restart With Workaround did not store `{KEY} = \"on\"` in the settings file"),
    );
    let restarted = harness_support::take_radv_restart_request();
    ctx.expect(
        restarted,
        "radv-restart-requested",
        "Restart With Workaround did not ask for the restart",
    );
    ctx.expect(
        ctx.app.is_open(),
        "radv-window-stays",
        "the harness build closed the main window for the faked restart",
    );
    if let Some(credit) = credit {
        credit.judge(closed && stored && restarted);
    }
}
