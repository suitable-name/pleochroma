//! Window checks of the whole-window dialogs, the page dialogs and the facts of the Slint sources
//! that the other check files do not hold: focus after a click, Return and the backdrop in every
//! dialog, long names and chips, the screen list, and the shared parts. They run in the
//! `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens -- behavior_`).
//!
//! They assert properties, texts, sizes, callbacks and source text; never pixels.

use super::{
    BREAKPOINTS, SCALE, SCREENS, Screen, Setup,
    checks::press,
    click, click_label,
    dialogs::{
        COPY_PROBLEM, add_coordinator_link, forget_dialog, pair_at, set_switcher_rows, wizard_at,
    },
    expected,
    gui_parts::{Check, expect, labelled, until, window},
    model, pages, s, screen, shoot,
};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use pleochroma_worker::{
    control::backend::{CoordinatorBackend, CoordinatorState},
    gui::{
        app::{
            ActiveBackend, AddState, AppWindow, DevicesState, JobsState, PairState, RenderState,
            SettingsState, ShellState, SwitcherState, WizardState, WorkerModeState,
        },
        pages::{pair, pair::validity_text, settings, worker_mode},
    },
    test_support::{
        TempDir,
        gui::{FakeBackend, RecordingBackend},
    },
};
use slint::{ComponentHandle, platform::Key};
use std::{
    cell::Cell,
    path::Path,
    rc::Rc,
    sync::Arc,
    thread::{self, ThreadId},
    time::Duration,
};
use uiprobe::{AccessibleRole, ElementHandle, prelude::*, screenshot};

/// Every check, in the order it runs.
pub const CHECKS: [Check; 22] = [
    (
        "behavior_overlay_keeps_escape_after_a_click",
        escape_after_a_click,
    ),
    ("behavior_return_works_in_every_dialog", return_in_every_dialog),
    ("behavior_backdrop_closes_every_dialog_alike", backdrop_alike),
    (
        "behavior_long_names_stay_inside_the_fields",
        long_names_stay_inside,
    ),
    ("behavior_pair_chips_stay_inside_the_card", chips_inside_the_card),
    (
        "behavior_popup_entries_and_help_card",
        popup_entries_and_help_card,
    ),
    ("behavior_screens_cover_the_extra_sizes", screens_cover_sizes),
    ("behavior_a_screen_with_a_missing_text_fails", missing_text_fails),
    ("behavior_screen_setup_takes_its_numbers", setup_takes_numbers),
    ("behavior_icons_come_from_one_file", icons_from_one_file),
    ("behavior_one_modal_and_one_dialog_button", one_modal_and_button),
    ("behavior_page_names_come_from_one_function", page_names_once),
    ("behavior_forget_is_the_danger_choice", forget_is_danger),
    (
        "behavior_code_lifetime_follows_the_real_expiry",
        lifetime_follows_the_expiry,
    ),
    ("behavior_page_dialogs_block_the_window", page_dialogs_block),
    (
        "behavior_page_dialogs_close_with_the_coordinator",
        page_dialogs_close,
    ),
    (
        "behavior_add_render_dialog_fits_with_a_notice",
        add_dialog_fits_with_notice,
    ),
    (
        "behavior_leaving_the_help_page_forgets_the_link",
        leaving_forgets_the_link,
    ),
    (
        "behavior_the_library_card_has_one_layout",
        library_has_one_layout,
    ),
    ("behavior_log_rows_are_one_model", log_rows_are_one_model),
    (
        "behavior_the_help_page_holds_the_code_wiping",
        help_code_is_wiped,
    ),
    (
        "behavior_settings_writes_share_one_thread",
        settings_writes_share_a_thread,
    ),
];

/// The text of the file `relative` below the worker's folder.
fn source(relative: &str) -> Result<String, Finding> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .map_err(|e| Finding::simple("source", format!("cannot read {}: {e}", path.display())))
}

/// A counter and the callback body that bumps it.
fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let hits = Rc::new(Cell::new(0_u32));
    let bump = Rc::clone(&hits);
    (hits, move || bump.set(bump.get() + 1))
}

/// The largest element named `label`: the card of a dialog, not a button of the same name.
fn card(window: &AppWindow, label: &str) -> Result<ElementHandle, Finding> {
    let area = |e: &ElementHandle| e.size().width * e.size().height;
    labelled(window, label)
        .into_iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)))
        .ok_or_else(|| Finding::simple("parts", format!("no card named {label}")))
}

/// Clicks the title area of the card named `label`: inside the card, on no control.
fn click_inside(window: &AppWindow, label: &str) -> Result<(), Finding> {
    let at = card(window, label)?.absolute_position();
    click(window, at.x + 30.0, at.y + 30.0);
    Ok(())
}

/// True when `inner` lies inside `outer`, with half a pixel of slack.
fn inside(outer: &ElementHandle, inner: &ElementHandle) -> bool {
    let (o, i) = (outer.absolute_position(), inner.absolute_position());
    let (os, is) = (outer.size(), inner.size());
    i.x >= o.x - 0.5
        && i.y >= o.y - 0.5
        && i.x + is.width <= o.x + os.width + 0.5
        && i.y + is.height <= o.y + os.height + 0.5
}

/// A click inside a dialog, or a step change of the wizard, does not let the keyboard out:
/// Escape still closes, and no key reaches the shell. Fails when the overlay loses the focus
/// with a click, and when a click on an empty part of the card falls through to the backdrop,
/// which closes the dialog with what was typed.
fn escape_after_a_click() -> Result<(), Finding> {
    let add = window(0)?;
    add_coordinator_link(&add);
    let (add_closes, bump) = counter();
    add.global::<AddState>().on_close_requested(bump);
    pump(300);
    click_inside(&add, "Add a coordinator")?;
    expect(
        add_closes.get() == 0,
        "a click inside the card closes Add a coordinator",
    )?;
    press(&add, Key::Escape);
    expect(
        add_closes.get() == 1,
        "after a click inside the card Escape does not close Add a coordinator",
    )?;

    let pairing = window(0)?;
    pair_at(&pairing, 0, 1);
    let (pair_closes, bump) = counter();
    pairing.global::<PairState>().on_close_requested(bump);
    pump(300);
    click_inside(&pairing, "Connect a phone")?;
    expect(
        pair_closes.get() == 0,
        "a click inside the card closes the pairing dialog",
    )?;
    press(&pairing, Key::Escape);
    expect(
        pair_closes.get() == 1,
        "after a click inside the card Escape does not close the pairing dialog",
    )?;

    let forget = window(0)?;
    forget_dialog(&forget);
    pump(300);
    click_inside(&forget, "Disconnect Garage coordinator")?;
    press(&forget, Key::Escape);
    expect(
        !forget.global::<SwitcherState>().get_forget_open(),
        "after a click inside the card Escape does not close the forget confirmation",
    )?;

    let wizard = window(0)?;
    let (starts, bump) = counter();
    wizard.global::<ShellState>().on_stop_start(bump);
    wizard_at(&wizard, 0, 0);
    pump(300);
    click_label(&wizard, "Next")?;
    expect(
        wizard.global::<WizardState>().get_step() == 1,
        "the click on Next did not change the step",
    )?;
    for _ in 0..8 {
        press(&wizard, Key::Backtab);
        press(&wizard, " ");
    }
    expect(
        starts.get() == 0,
        "after a step change the keyboard reached Start of the shell",
    )
}

/// Return does the default action in the wizard's name field, in "Add a coordinator", in the
/// pairing dialog and in the forget confirmation.
fn return_in_every_dialog() -> Result<(), Finding> {
    let wizard = window(0)?;
    wizard_at(&wizard, 1, 0);
    pump(300);
    press(&wizard, Key::Return);
    expect(
        wizard.global::<WizardState>().get_step() == 2,
        "Return in the wizard's name field does not go on",
    )?;

    let add = window(0)?;
    add_coordinator_link(&add);
    let (connects, bump) = counter();
    add.global::<AddState>().on_connect(bump);
    pump(300);
    press(&add, Key::Return);
    expect(connects.get() == 1, "Return does not connect")?;

    let paired = window(0)?;
    pair_at(&paired, 0, 2);
    let (closes, bump) = counter();
    paired.global::<PairState>().on_close_requested(bump);
    pump(300);
    press(&paired, Key::Return);
    expect(closes.get() == 1, "Return does not close the paired dialog")?;

    let forget = window(0)?;
    forget_dialog(&forget);
    let (forgotten, bump) = counter();
    forget.global::<SwitcherState>().on_forget_confirmed(bump);
    pump(300);
    press(&forget, Key::Return);
    expect(
        !forget.global::<SwitcherState>().get_forget_open() && forgotten.get() == 0,
        "Return in the forget confirmation does not cancel it",
    )
}

/// A click on the backdrop asks the pairing dialog and "Add a coordinator" to close and cancels
/// the forget confirmation, and forgets nothing.
fn backdrop_alike() -> Result<(), Finding> {
    let pairing = window(0)?;
    pair_at(&pairing, 0, 1);
    let (pair_closes, bump) = counter();
    pairing.global::<PairState>().on_close_requested(bump);
    pump(300);
    click(&pairing, 5.0, 5.0);
    expect(
        pair_closes.get() == 1,
        "the pairing dialog ignores the backdrop",
    )?;

    let add = window(0)?;
    add_coordinator_link(&add);
    let (add_closes, bump) = counter();
    add.global::<AddState>().on_close_requested(bump);
    pump(300);
    click(&add, 5.0, 5.0);
    expect(
        add_closes.get() == 1,
        "Add a coordinator ignores the backdrop",
    )?;

    let forget = window(0)?;
    forget_dialog(&forget);
    let (forgotten, bump) = counter();
    forget.global::<SwitcherState>().on_forget_confirmed(bump);
    pump(300);
    click(&forget, 5.0, 5.0);
    expect(
        !forget.global::<SwitcherState>().get_forget_open() && forgotten.get() == 0,
        "the backdrop does not cancel the forget confirmation",
    )
}

/// A name of 64 wide characters stays inside its field's card, in the wizard and in the
/// pairing dialog.
fn long_names_stay_inside() -> Result<(), Finding> {
    let long = "W".repeat(64);
    let wizard = window(0)?;
    wizard_at(&wizard, 1, 0);
    wizard.global::<WizardState>().set_name(s(&long));
    pump(300);
    let outer = card(&wizard, "First-run setup")?;
    let field = card(&wizard, "Coordinator name")?;
    expect(
        inside(&outer, &field),
        "the wizard's name field leaves the card with a long name",
    )?;

    let pairing = window(0)?;
    pair_at(&pairing, 0, 2);
    pairing.global::<PairState>().set_device_name(s(&long));
    pump(300);
    let outer = card(&pairing, "Connect a phone")?;
    let field = card(&pairing, "Device name")?;
    expect(
        inside(&outer, &field),
        "the device name field leaves the card with a long name",
    )
}

/// The three address chips of a code stay inside the card at the smallest window.
fn chips_inside_the_card() -> Result<(), Finding> {
    let window = window(0)?;
    screenshot::set_window_size(window.window(), (640, 480), SCALE);
    pair_at(&window, 0, 1);
    pump(300);
    let outer = card(&window, "Connect a phone")?;
    let left = outer.absolute_position().x;
    let right = left + outer.size().width;
    let chips: Vec<ElementHandle> =
        ElementHandle::find_by_element_type_name(&window, "KitChip").collect();
    expect(
        chips.len() == 3,
        "the code does not show three address chips",
    )?;
    for chip in chips {
        let x = chip.absolute_position().x;
        expect(
            x >= left - 0.5 && x + chip.size().width <= right + 0.5,
            "an address chip widens the body past the card",
        )?;
    }
    Ok(())
}

/// The entries of the two popups take the keyboard (a focus scope that activates), and the help
/// card of "Add a coordinator" takes the height of its content.
fn popup_entries_and_help_card() -> Result<(), Finding> {
    let parts = source("ui/parts.slint")?;
    let entry = parts
        .split_once("export component MenuEntry")
        .and_then(|(_, rest)| rest.split_once("export component ConfirmDialog"))
        .map_or_default(|(body, _)| body.to_owned());
    let switcher = source("ui/switcher.slint")?;
    expect(
        entry.contains("fs := ActivateScope {") && switcher.contains("row-fs := ActivateScope {"),
        "a popup entry does not take the keyboard",
    )?;
    let add = source("ui/add_coordinator.slint")?;
    expect(
        add.contains("height: help.preferred-height;"),
        "the help card does not take the height of its content",
    )?;
    let window = window(0)?;
    set_switcher_rows(&window, 2);
    pump(200);
    click_label(&window, "Coordinator: Studio coordinator")?;
    expect(
        !labelled(&window, "Add a coordinator\u{2026}").is_empty(),
        "the switcher popup did not open",
    )
}

/// The layout-sensitive screens are also shot above the breakpoints, wide and short, narrow and
/// tall, and scaled.
fn screens_cover_sizes() -> Result<(), Finding> {
    for (width, height) in [(821_u32, 640_u32), (704, 640), (900, 480), (640, 760)] {
        expect(
            BREAKPOINTS
                .iter()
                .any(|&(w, h, _)| (w, h) == (width, height)),
            &format!("no picture at {width} x {height}"),
        )?;
    }
    expect(
        BREAKPOINTS.iter().any(|&(_, _, scale)| scale > 1.4),
        "no picture at a scale of 1.5",
    )?;
    for name in [
        "overview",
        "pair_computer",
        "add_coordinator_link",
        "wizard_library",
    ] {
        expect(
            SCREENS
                .iter()
                .any(|screen| screen.name == name && screen.extra == BREAKPOINTS),
            &format!("{name} is not shot at the extra sizes"),
        )?;
    }
    Ok(())
}

/// A screen whose texts are not on the window fails the run. Fails when `shoot` stops asking
/// what the screen must show.
fn missing_text_fails() -> Result<(), Finding> {
    let out = TempDir::new("gui-screen-check");
    expect(
        expected::labels("wizard_start").is_some(),
        "the wizard's screen lists no texts",
    )?;
    let wrong: Screen = screen("wizard_start", Setup::Plain(pages::overview));
    expect(
        shoot(&wrong, out.path()).is_err(),
        "a screen without its texts passed",
    )
}

/// Screen setup takes its numbers as a parameter, so there is no wrapper function per number.
fn setup_takes_numbers() -> Result<(), Finding> {
    for name in [
        "wizard_start",
        "wizard_library",
        "pair_phone",
        "pair_computer",
    ] {
        expect(
            SCREENS
                .iter()
                .any(|screen| screen.name == name && matches!(screen.setup, Setup::Two(..))),
            &format!("{name} is not set up from two numbers"),
        )?;
    }
    for name in [
        "settings_general",
        "settings_network",
        "settings_backup_dialog",
    ] {
        expect(
            SCREENS
                .iter()
                .any(|screen| screen.name == name && matches!(screen.setup, Setup::One(..))),
            &format!("{name} is not set up from one number"),
        )?;
    }
    Ok(())
}

/// Each icon path of the coordinator window is written once, in `icons.slint`.
fn icons_from_one_file() -> Result<(), Finding> {
    let icons = source("ui/icons.slint")?;
    let paths: Vec<&str> = icons
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|text| text.starts_with('M'))
        .collect();
    expect(paths.len() > 20, "the icon file holds too few icons")?;
    for file in [
        "ui/pages/devices.slint",
        "ui/pages/jobs.slint",
        "ui/pages/library.slint",
        "ui/pages/render.slint",
        "ui/pages/settings_sections.slint",
        "ui/pages/page_parts.slint",
        "ui/wizard.slint",
        "ui/switcher.slint",
    ] {
        let text = source(file)?;
        for path in &paths {
            expect(
                !text.contains(*path),
                &format!("{file} writes an icon of icons.slint out again"),
            )?;
        }
    }
    expect(
        !source("ui/pages/devices.slint")?.contains("DevIcons"),
        "the Devices page has icons of its own",
    )
}

/// One `Modal` and one dialog button exist, only the overlay draws the backdrop, and the page
/// dialogs of Devices and Jobs are that `Modal`, so they follow the theme's high contrast.
fn one_modal_and_button() -> Result<(), Finding> {
    let parts = source("ui/parts.slint")?;
    expect(
        parts.matches("component Modal ").count() == 1
            && parts.matches("component DialogButton ").count() == 1,
        "the shared Modal or DialogButton is not there once",
    )?;
    expect(
        source("ui/overlay.slint")?.contains("backdrop: Theme.overlay-backdrop;"),
        "the overlay's backdrop is not the theme's",
    )?;
    for file in [
        "ui/pages/devices.slint",
        "ui/pages/jobs.slint",
        "ui/pages/render_add_dialog.slint",
        "ui/pages/settings.slint",
    ] {
        let text = source(file)?;
        expect(
            !text.contains("overlay-backdrop") && !text.contains("component Modal"),
            &format!("{file} draws a dialog frame of its own"),
        )?;
    }
    expect(
        source("ui/pages/devices.slint")?.contains(": Modal {")
            && source("ui/pages/jobs.slint")?.contains(": Modal {"),
        "Devices or Jobs does not use the shared Modal",
    )
}

/// The sidebar entries and the top bar take the page names from one function.
fn page_names_once() -> Result<(), Finding> {
    let frame = source("ui/frame.slint")?;
    let rows = frame.matches("NavRow { ").count();
    expect(
        rows >= 9 && frame.matches("name: root.title(").count() == rows,
        "a sidebar entry writes its page name itself",
    )?;
    expect(
        frame.contains("H1 { text: root.title(ShellState.page);"),
        "the top bar writes its page name itself",
    )
}

/// Forget is the danger button, and Cancel holds the focus when the confirmation opens.
fn forget_is_danger() -> Result<(), Finding> {
    let switcher = source("ui/switcher.slint")?;
    expect(
        switcher.contains("confirm-kind: 2;"),
        "the forget button is not the danger button",
    )?;
    let window = window(0)?;
    forget_dialog(&window);
    let (forgotten, bump) = counter();
    window.global::<SwitcherState>().on_forget_confirmed(bump);
    pump(300);
    press(&window, " ");
    expect(
        !window.global::<SwitcherState>().get_forget_open() && forgotten.get() == 0,
        "Cancel does not hold the focus",
    )
}

/// The pairing dialog says how long the code of the coordinator really lives (ten minutes
/// here), not a sentence typed into the window.
fn lifetime_follows_the_expiry() -> Result<(), Finding> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    backend.set_code_lifetime(600);
    let window = window(0)?;
    pair::wire(&window, &ActiveBackend::new(backend));
    let state = window.global::<PairState>();
    state.invoke_open_requested(0);
    until("the pairing dialog shows its code", || {
        state.get_phase() == 1
    })?;
    expect(
        state.get_validity_text().as_str() == validity_text(Duration::from_secs(600)),
        "the lifetime text is not that of the code",
    )
}

/// An open page dialog (Jobs, and "Add a render computer") keeps the sidebar and the keyboard
/// out. Fails when the dialog covers only the page.
fn page_dialogs_block() -> Result<(), Finding> {
    let jobs = window(3)?;
    jobs.global::<JobsState>().set_cancel_id(s("0001"));
    jobs.global::<JobsState>()
        .set_cancel_name(s("Final render"));
    pump(300);
    click(&jobs, 100.0, 122.0);
    expect(
        jobs.global::<ShellState>().get_page() == 3,
        "the sidebar reacted behind the Cancel question",
    )?;

    let render = window(2)?;
    let state = render.global::<RenderState>();
    state.set_add_open(true);
    state.set_add_phase(1);
    pump(300);
    let (closes, bump) = counter();
    state.on_add_close(bump);
    for _ in 0..12 {
        press(&render, Key::Tab);
        press(&render, Key::Backtab);
    }
    press(&render, Key::Escape);
    expect(
        closes.get() == 1,
        "after Tab presses Escape does not reach the Add dialog",
    )?;
    click(&render, 100.0, 122.0);
    expect(
        render.global::<ShellState>().get_page() == 2,
        "the sidebar reacted behind the Add dialog",
    )
}

/// The open dialogs of Settings, Devices and Jobs close when the shown coordinator changes.
fn page_dialogs_close() -> Result<(), Finding> {
    let change = |window: &AppWindow| {
        let shell = window.global::<ShellState>();
        shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
        pump(300);
    };
    let settings = window(5)?;
    settings.global::<SettingsState>().set_dialog(3);
    pump(200);
    change(&settings);
    expect(
        settings.global::<SettingsState>().get_dialog() == 0,
        "a Settings dialog stayed open",
    )?;
    let devices = window(1)?;
    devices
        .global::<DevicesState>()
        .set_rename_fp(s(&"ab".repeat(32)));
    pump(200);
    change(&devices);
    expect(
        devices.global::<DevicesState>().get_rename_fp().is_empty(),
        "a Devices dialog stayed open",
    )?;
    let jobs = window(3)?;
    jobs.global::<JobsState>().set_cancel_id(s("0001"));
    pump(200);
    change(&jobs);
    expect(
        jobs.global::<JobsState>().get_cancel_id().is_empty(),
        "a Jobs dialog stayed open",
    )
}

/// The "Add a render computer" card holds its footer at the smallest window also with a
/// notice.
fn add_dialog_fits_with_notice() -> Result<(), Finding> {
    let window = window(2)?;
    screenshot::set_window_size(window.window(), (640, 480), SCALE);
    let state = window.global::<RenderState>();
    state.set_add_open(true);
    state.set_add_phase(1);
    state.set_add_link_shown(s("pleochroma://pair"));
    state.set_add_notice(s(COPY_PROBLEM));
    pump(300);
    let outer = card(&window, "Add a render computer")?;
    for label in [COPY_PROBLEM, "Close"] {
        expect(
            labelled(&window, label)
                .iter()
                .any(|element| inside(&outer, element)),
            &format!("{label} is missing or sticks out of the card"),
        )?;
    }
    Ok(())
}

/// Leaving "Help another coordinator" empties the link field and forgets the code held for it.
fn leaving_forgets_the_link() -> Result<(), Finding> {
    let link = PairingLink::new(
        PeerRole::Worker,
        "Studio coordinator",
        vec!["127.0.0.1:1".parse().expect("an address")],
        7879,
        "GW1-abcDEF0123456789",
    )
    .build()
    .expect("a link");
    let window = window(7)?;
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    worker_mode::wire(&window, &ActiveBackend::new(backend));
    let state = window.global::<WorkerModeState>();
    state.set_link_text(link.as_str().into());
    state.invoke_link_edited(link.as_str().into());
    pump(200);
    expect(state.get_link_state() == 1, "the link was not taken")?;
    let shell = window.global::<ShellState>();
    shell.set_page(0);
    pump(200);
    expect(
        state.get_link_text().is_empty() && state.get_link_state() == 0,
        "the link stayed after the page was left",
    )?;
    shell.set_page(7);
    pump(200);
    state.set_link_state(1);
    state.invoke_connect();
    pump(200);
    expect(!state.get_busy(), "Connect still had the link of before")
}

/// The Help page keeps a pasted link as a `PairingLink`, whose token is a wiping string, and
/// keeps no text copy of it.
fn help_code_is_wiped() -> Result<(), Finding> {
    let link = source("../../crates/pleochroma-net/src/pairing/mod.rs")?;
    expect(
        link.contains("pub token: Zeroizing<String>,"),
        "the token of a pairing link is not wiped",
    )?;
    let page = source("src/gui/pages/worker_mode.rs")?;
    expect(
        page.contains("link: Option<PairingLink>,"),
        "the Help page holds the pasted code in another type",
    )
}

/// The writes of the Settings page run on one thread, one after the other. Fails when each
/// write gets a thread of its own, where an older value can be written last.
fn settings_writes_share_a_thread() -> Result<(), Finding> {
    let backend = Arc::new(RecordingBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&backend) as Arc<dyn CoordinatorBackend>);
    let window = window(5)?;
    settings::wire(&window, &active);
    let state = window.global::<SettingsState>();
    for key in ["allow_pairing", "discovery", "accept_workers"] {
        state.invoke_set_bool(key.into(), false);
    }
    let writers = || -> Vec<ThreadId> {
        backend
            .seen()
            .into_iter()
            .filter(|(method, _)| *method == "apply_settings")
            .map(|(_, thread)| thread)
            .collect()
    };
    until("the three writes reach the coordinator", || {
        writers().len() == 3
    })?;
    let writers = writers();
    expect(
        writers.iter().all(|id| *id == writers[0]) && writers[0] != thread::current().id(),
        "the writes of the Settings page ran on threads of their own",
    )
}

/// The wide and the narrow Library page are one layout: each control exists once.
fn library_has_one_layout() -> Result<(), Finding> {
    let library = source("ui/pages/library.slint")?;
    expect(
        library.matches("text: \"Change\u{2026}\";").count() == 1
            && library.matches("text: LibraryState.designs-text;").count() == 1,
        "the Library page holds its card twice",
    )?;
    for size in [(1180_u32, 760_u32), (640, 760)] {
        let window = window(4)?;
        screenshot::set_window_size(window.window(), size, SCALE);
        let state = window.global::<pleochroma_worker::gui::app::LibraryState>();
        state.set_loaded(true);
        state.set_has_library(true);
        state.set_path(s("D:/Designs/library.sqlite"));
        state.set_designs_text(s("12"));
        pump(300);
        // The button's own text carries the label too.
        let buttons = labelled(&window, "Change\u{2026}")
            .iter()
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
            .count();
        expect(buttons == 1, "the Change button is not there exactly once")?;
    }
    Ok(())
}

/// The Log page has one model of rows, so a row cannot read the time of another line.
fn log_rows_are_one_model() -> Result<(), Finding> {
    let log = source("ui/pages/log.slint")?;
    expect(
        log.matches("property <[").count() == 1 && log.contains("in property <[LogRow]> rows;"),
        "the Log page has more than one model of rows",
    )?;
    let window = window(6)?;
    let state = window.global::<pleochroma_worker::gui::app::LogState>();
    state.set_loaded(true);
    state.set_rows(model(vec![pleochroma_worker::gui::app::LogRow {
        time: s("14:00:00"),
        level: 2,
        message: s("one line"),
    }]));
    pump(300);
    expect(
        !labelled(&window, "14:00:00 info one line").is_empty(),
        "a row does not show its time, level and text together",
    )
}
