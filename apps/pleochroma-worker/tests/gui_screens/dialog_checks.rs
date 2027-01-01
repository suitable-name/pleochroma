//! Window checks of the dialogs' layout, keyboard and wording, and of the sources and the screen
//! list of this harness. They run in the `gui_screens` harness (`cargo test -p pleochroma-worker
//! --test gui_screens -- dialog_ screens_`).
//!
//! They assert properties, texts, sizes and callbacks through the window, and facts of the Slint
//! sources as text; never pixels.

use super::{
    SCALE, SCREENS,
    checks::press,
    click, click_label,
    dialogs::{
        COPY_PROBLEM, LONG_ERROR, add_coordinator_error, add_coordinator_link, forget_dialog,
        pair_at, set_switcher_rows, wizard_at,
    },
    expected,
    gui_parts::{Check, expect, labelled, window},
    masked_link,
};
use pleochroma_net::messages::PeerRole;
use pleochroma_worker::gui::{
    app::{AddState, AppWindow, PairState, ShellState, SwitcherState, WizardState},
    pages::{
        pair::{validity_text, window_is_active},
        wizard::{GpuProbe, gpu_note, open as open_wizard, show_gpu_note},
    },
};
use slint::{ComponentHandle, platform::Key};
use std::{cell::Cell, path::Path, rc::Rc, time::Duration};
use uiprobe::{ElementHandle, prelude::*, screenshot};

/// Every check, in the order it runs.
pub const CHECKS: [Check; 22] = [
    (
        "dialog_pair_window_activity_ignores_tab",
        pair_activity_ignores_tab,
    ),
    (
        "dialog_pair_notice_shows_in_every_phase",
        pair_notice_every_phase,
    ),
    (
        "dialog_pair_remove_access_is_reachable_by_keyboard",
        pair_remove_by_keyboard,
    ),
    (
        "dialog_pair_body_stays_inside_short_windows",
        pair_inside_short_windows,
    ),
    (
        "dialog_switcher_menu_scrolls_past_a_maximum_height",
        switcher_scrolls,
    ),
    (
        "dialog_switcher_menu_closes_after_a_keyboard_entry",
        switcher_closes_by_keyboard,
    ),
    (
        "dialog_more_menu_closes_after_a_keyboard_entry",
        more_closes_by_keyboard,
    ),
    (
        "dialog_add_wraps_steps_and_long_errors",
        add_wraps_steps_and_errors,
    ),
    (
        "dialog_sources_drop_the_dead_parts",
        sources_drop_dead_parts,
    ),
    ("dialog_wizard_gpu_note_follows_the_build", wizard_gpu_note),
    (
        "screens_use_the_formatters_of_the_app",
        screens_use_formatters,
    ),
    ("screens_cover_the_states", screen_list_covers_states),
    ("screens_list_what_they_show", screens_list_labels),
    (
        "screens_click_label_fails_on_a_missing_control",
        click_label_fails,
    ),
    (
        "dialog_shared_parts_are_defined_once",
        shared_parts_defined_once,
    ),
    (
        "dialog_fields_and_icons_come_from_the_kit",
        fields_and_icons,
    ),
    (
        "dialog_confirmation_focuses_the_safe_button",
        confirmation_focuses_safe_button,
    ),
    (
        "dialog_wizard_name_field_accepts_return",
        wizard_name_accepts_return,
    ),
    ("dialog_add_connects_on_return", add_connects_on_return),
    (
        "dialog_backdrop_click_closes_pair_and_add",
        backdrop_closes_pair_and_add,
    ),
    (
        "dialog_pair_hints_follow_the_network_and_lifetime",
        pair_hints,
    ),
    (
        "dialog_sidebar_tabs_expose_state_and_counts",
        sidebar_tabs_expose_state,
    ),
];

/// The words of the "Add a coordinator" help card (also the accessible name of its first step).
const ADD_STEP_ONE: &str =
    "On a coordinator with a window: Settings → Security → Remote administration → Create code";

/// A window of `size` on page 0.
fn sized_window(size: (u32, u32)) -> Result<AppWindow, Finding> {
    let window = window(0)?;
    screenshot::set_window_size(window.window(), size, SCALE);
    pump(300);
    Ok(window)
}

/// The lower edge of `element` in window pixels.
fn bottom(element: &ElementHandle) -> f32 {
    element.absolute_position().y + element.size().height
}

/// The first element named `label`, or a finding.
fn first(window: &AppWindow, label: &str) -> Result<ElementHandle, Finding> {
    labelled(window, label)
        .into_iter()
        .next()
        .ok_or_else(|| Finding::simple("parts", format!("the window has no element named {label}")))
}

/// A counter and the callback body that bumps it.
fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let hits = Rc::new(Cell::new(0_u32));
    let bump = Rc::clone(&hits);
    (hits, move || bump.set(bump.get() + 1))
}

/// The text of the Slint source `ui/<name>`.
fn ui_text(name: &str) -> Result<String, Finding> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join(name);
    std::fs::read_to_string(&path)
        .map_err(|e| Finding::simple("source", format!("cannot read {}: {e}", path.display())))
}

/// The Slint sources of one folder (`ui` or `ui/pages`): file name and text, sorted by name.
fn slint_files(folder: &str) -> Result<Vec<(String, String)>, Finding> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    let entries = std::fs::read_dir(&path)
        .map_err(|e| Finding::simple("source", format!("cannot list {}: {e}", path.display())))?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let file = entry.path();
        if file.extension().is_some_and(|ext| ext == "slint") {
            let text = std::fs::read_to_string(&file).map_err(|e| {
                Finding::simple("source", format!("cannot read {}: {e}", file.display()))
            })?;
            files.push((entry.file_name().to_string_lossy().into_owned(), text));
        }
    }
    files.sort();
    Ok(files)
}

/// The pairing dialog asks the real window whether it is active; Tab does not change it.
fn pair_activity_ignores_tab() -> Result<(), Finding> {
    expect(
        !ui_text("pair_dialog.slint")?.contains("PairState.focused"),
        "the pairing dialog still keeps its own focus proxy",
    )?;
    let window = window(0)?;
    pair_at(&window, 0, 1);
    pump(200);
    for _ in 0..6 {
        press(&window, Key::Tab);
        expect(
            window_is_active(&window),
            "the window reads as inactive after a Tab inside the pairing dialog",
        )?;
    }
    Ok(())
}

/// The footer notice shows in every phase, and a long one wraps.
fn pair_notice_every_phase() -> Result<(), Finding> {
    for (mode, phase) in [(0, 0), (0, 1), (1, 1), (0, 2), (0, 3), (0, 4), (0, 5)] {
        let window = sized_window((640, 480))?;
        pair_at(&window, mode, phase);
        window.global::<PairState>().set_notice(COPY_PROBLEM.into());
        pump(300);
        expect(
            labelled(&window, COPY_PROBLEM).len() == 1,
            "the notice is not shown exactly once in this phase",
        )?;
    }
    let window = sized_window((640, 480))?;
    pair_at(&window, 1, 1);
    let long = format!("{COPY_PROBLEM} {LONG_ERROR}");
    window
        .global::<PairState>()
        .set_notice(long.as_str().into());
    pump(300);
    let notice = first(&window, &long)?;
    expect(
        notice.size().height > 16.0 && bottom(&notice) <= 480.0,
        "a long notice does not wrap inside the window",
    )
}

/// "Not my device — remove access" can be reached and pressed with the keyboard.
fn pair_remove_by_keyboard() -> Result<(), Finding> {
    expect(
        !ui_text("pair_dialog.slint")?.contains("DangerGhost"),
        "the pairing dialog still draws its own danger button",
    )?;
    let window = window(0)?;
    pair_at(&window, 0, 2);
    let (hits, bump) = counter();
    window.global::<PairState>().on_remove_device(bump);
    pump(200);
    for _ in 0..12 {
        press(&window, Key::Tab);
        press(&window, " ");
        if hits.get() > 0 {
            return Ok(());
        }
    }
    Err(Finding::simple(
        "keyboard",
        "Tab and Space never pressed \"Not my device\"".to_owned(),
    ))
}

/// In short windows the dialog's footer, chips and stale-code button stay on screen.
fn pair_inside_short_windows() -> Result<(), Finding> {
    for (width, height) in [(900_u32, 480_u32), (640, 480)] {
        let (w, h) = (width as f32, height as f32);
        for (mode, phase) in [(0, 1), (1, 1), (1, 3)] {
            let window = sized_window((width, height))?;
            pair_at(&window, mode, phase);
            pump(300);
            let close = first(&window, "Close")?;
            expect(bottom(&close) <= h, "the Close button left the window")?;
            for chip in ElementHandle::find_by_element_type_name(&window, "KitChip") {
                expect(
                    chip.absolute_position().x + chip.size().width <= w,
                    "an address chip left the window",
                )?;
            }
            if phase == 3 {
                let again = first(&window, "Show a new code")?;
                expect(
                    bottom(&again) <= close.absolute_position().y + 0.5,
                    "the stale code's button sits on the footer",
                )?;
            }
        }
    }
    Ok(())
}

/// Ten saved coordinators scroll; "Add a coordinator…" stays inside a short window.
fn switcher_scrolls() -> Result<(), Finding> {
    let window = sized_window((640, 480))?;
    set_switcher_rows(&window, 10);
    pump(200);
    click_label(&window, "Coordinator: Studio coordinator")?;
    let add = first(&window, "Add a coordinator…")?;
    expect(
        bottom(&add) <= 480.0,
        "\"Add a coordinator…\" is below the window with ten saved coordinators",
    )
}

/// A keyboard activation of a switcher entry closes the popup.
fn switcher_closes_by_keyboard() -> Result<(), Finding> {
    let window = window(0)?;
    set_switcher_rows(&window, 2);
    let (hits, bump) = counter();
    window.global::<SwitcherState>().on_add_requested(bump);
    pump(200);
    click_label(&window, "Coordinator: Studio coordinator")?;
    first(&window, "Add a coordinator…")?.invoke_accessible_default_action();
    pump(300);
    expect(
        hits.get() == 1,
        "the entry did not ask to add a coordinator",
    )?;
    expect(
        labelled(&window, "Add a coordinator…").is_empty(),
        "the switcher stayed open after a keyboard activation",
    )
}

/// A keyboard activation of a More entry closes the menu.
fn more_closes_by_keyboard() -> Result<(), Finding> {
    let window = window(0)?;
    let (hits, bump) = counter();
    window.global::<ShellState>().on_quit(bump);
    pump(200);
    click_label(&window, "More")?;
    first(&window, "Quit")?.invoke_accessible_default_action();
    pump(300);
    expect(hits.get() == 1, "the Quit entry did not quit")?;
    expect(
        labelled(&window, "Quit").is_empty(),
        "the More menu stayed open after a keyboard activation",
    )
}

/// The help steps wrap instead of overflowing, and a long error keeps the footer inside.
fn add_wraps_steps_and_errors() -> Result<(), Finding> {
    expect(
        !ui_text("add_coordinator.slint")?.contains("height: 190px"),
        "the help card has a fixed height again",
    )?;
    let window = sized_window((640, 480))?;
    add_coordinator_link(&window);
    pump(300);
    let step = first(&window, ADD_STEP_ONE)?;
    // Compare with a single line of the same style. A taller fixed row cannot pass.
    let short = first(&window, "On a server without a window: run")?;
    let height = step.size().height;
    let single = short.size().height;
    let right = step.absolute_position().x + step.size().width;
    expect(
        height >= 30.0 && height > single && right <= 640.0,
        &format!(
            "the first help step must wrap inside the window ({height}px vs {single}px, right edge {right}px)"
        ),
    )?;
    let window = sized_window((640, 480))?;
    add_coordinator_error(&window);
    pump(300);
    let error = first(&window, LONG_ERROR)?;
    expect(
        error.size().height > 16.0 && bottom(&error) <= 480.0,
        "a long connect error does not wrap inside the window",
    )?;
    expect(
        bottom(&first(&window, "Close")?) <= 480.0,
        "a long connect error pushes the footer out of the window",
    )
}

/// The dead parts and names are gone from the Slint sources, and the shader card reads
/// its `running` flag.
fn sources_drop_dead_parts() -> Result<(), Finding> {
    for (name, text) in slint_files("ui")? {
        for needle in [
            "wizard-finished",
            "ZIcons",
            "PageStub",
            "KitGlass",
            "KitSwitchRow",
            " mono:",
            "problem-action",
        ] {
            expect(
                !text.contains(needle),
                &format!("{name} still has {needle}"),
            )?;
        }
    }
    expect(
        ui_text("shader_card.slint")?.contains("ShaderCardState.running"),
        "the shader card does not read its running flag",
    )
}

/// The wizard's graphics note follows the adapter probe: checking, found with a name,
/// none, and a build without the graphics card renderer; the window shows what it is given and
/// starts on "checking" before the probe answers.
fn wizard_gpu_note() -> Result<(), Finding> {
    let found = GpuProbe::Found("Example graphics card".to_owned());
    let found_note = gpu_note(true, &found);
    let missing_note = gpu_note(true, &GpuProbe::Missing);
    let notes = [
        gpu_note(true, &GpuProbe::Checking),
        found_note.clone(),
        missing_note.clone(),
        gpu_note(true, &GpuProbe::Unchecked),
        gpu_note(false, &found),
    ];
    for (n, note) in notes.iter().enumerate() {
        expect(!note.is_empty(), "a graphics note is empty")?;
        expect(
            notes.iter().skip(n + 1).all(|other| other != note),
            "two graphics notes read the same",
        )?;
    }
    expect(
        found_note.contains("Example graphics card"),
        "the note does not name the card",
    )?;
    expect(
        gpu_note(false, &GpuProbe::Checking) == gpu_note(false, &GpuProbe::Missing),
        "a build without the renderer waits for a probe",
    )?;
    let window = window(0)?;
    open_wizard(&window);
    // The probe answers through the event loop, which has not run yet.
    let state = window.global::<WizardState>();
    expect(
        state.get_gpu_note().as_str() == gpu_note(cfg!(feature = "gpu"), &GpuProbe::Checking),
        "the wizard does not start on \"checking\"",
    )?;
    show_gpu_note(&window, true, &found);
    expect(
        state.get_gpu_note().as_str() == found_note,
        "the window does not show a found card",
    )?;
    show_gpu_note(&window, true, &GpuProbe::Missing);
    expect(
        state.get_gpu_note().as_str() == missing_note,
        "the window does not show a missing card",
    )
}

/// The screens show what the app's own formatters make.
fn screens_use_formatters() -> Result<(), Finding> {
    let window = window(0)?;
    add_coordinator_link(&window);
    pump(200);
    let add = window.global::<AddState>();
    expect(
        add.get_status_text().as_str() == "Link looks valid",
        "the Add screen does not show the app's status text",
    )?;
    expect(
        add.get_link_expires().starts_with("Lasts"),
        "the Add screen does not show the app's expiry text",
    )?;
    pair_at(&window, 1, 1);
    let shown = window.global::<PairState>().get_link_shown();
    expect(
        shown.as_str() == masked_link(PeerRole::Viewer, "192.168.178.40"),
        "the pairing screen's link is not the app's masked link",
    )?;
    expect(
        !shown.contains("abcDEF0123456789"),
        "the pairing screen shows the code of the link",
    )?;
    expect(
        window.global::<PairState>().get_validity_text().as_str()
            == validity_text(Duration::from_secs(180)),
        "the pairing screen's lifetime is not the app's text",
    )
}

/// The screen list holds the states the dialogs need and the sizes that break them.
fn screen_list_covers_states() -> Result<(), Finding> {
    for name in [
        "pair_making",
        "pair_paused",
        "pair_problem",
        "pair_removed",
        "pair_notice",
        "pair_copied",
        "pair_computer_expired",
        "add_coordinator_refused",
        "add_coordinator_error",
        "add_coordinator_busy",
        "wizard_library_folder",
        "wizard_library_error",
        "wizard_done_error",
        "switcher_many",
        "more_menu_remote",
        "shell_starting",
        "shell_stopped",
        "shell_problem",
        "banner_warning_long",
        "banner_problem_long",
        "shader_cache_building",
        "settings_restore_dialog",
        "devices_rename_dialog",
        "devices_remove_dialog",
        "jobs_cancel_dialog",
        "jobs_delete_dialog",
    ] {
        expect(
            SCREENS.iter().any(|screen| screen.name == name),
            &format!("the screen list has no {name}"),
        )?;
    }
    let pair = SCREENS
        .iter()
        .find(|screen| screen.name == "pair_computer")
        .ok_or_else(|| Finding::simple("parts", "no pair_computer screen".to_owned()))?;
    expect(
        pair.extra.iter().any(|&(w, h, _)| (w, h) == (900, 480))
            && pair.extra.iter().any(|&(_, _, scale)| scale > 1.0),
        "the pairing screen is not shot wide and short, and scaled",
    )
}

/// Every screen names the labels it must show.
fn screens_list_labels() -> Result<(), Finding> {
    for screen in SCREENS {
        expect(
            expected::labels(screen.name).is_some(),
            &format!("{} lists no labels it must show", screen.name),
        )?;
    }
    Ok(())
}

/// A click on a control the window does not have is a finding, not a silent no-op.
fn click_label_fails() -> Result<(), Finding> {
    let window = window(0)?;
    expect(
        click_label(&window, "A control that does not exist").is_err(),
        "click_label passes for a missing control",
    )
}

/// The shared parts are defined once, in `parts.slint`.
fn shared_parts_defined_once() -> Result<(), Finding> {
    let mut files = slint_files("ui")?;
    files.extend(slint_files("ui/pages")?);
    for part in [
        "Step",
        "Caps",
        "Dot",
        "StatusDot",
        "MenuEntry",
        "ConfirmDialog",
    ] {
        let needle = format!("component {part} ");
        let owners: Vec<&str> = files
            .iter()
            .filter(|(_, text)| text.contains(&needle))
            .map(|(name, _)| name.as_str())
            .collect();
        expect(
            owners == ["parts.slint"],
            &format!("{part} is not defined exactly once, in parts.slint"),
        )?;
    }
    Ok(())
}

/// Text fields and icons come from the kit and the icon set, and the name field exists.
fn fields_and_icons() -> Result<(), Finding> {
    for (name, text) in slint_files("ui")? {
        expect(
            !text.contains("Consolas"),
            &format!("{name} names a font family"),
        )?;
    }
    for name in ["wizard.slint", "pair_dialog.slint"] {
        expect(
            !ui_text(name)?.contains("TextInput {"),
            &format!("{name} draws a raw text input"),
        )?;
    }
    for line in ui_text("add_coordinator.slint")?.lines() {
        if line.contains("text: \"Paste\"") {
            expect(
                line.contains("CIcons.paste"),
                "a Paste button does not use the paste icon",
            )?;
        }
    }
    let window = window(0)?;
    pair_at(&window, 0, 2);
    pump(200);
    expect(
        !labelled(&window, "Device name").is_empty(),
        "the paired screen has no Device name field",
    )
}

/// A confirmation opens on its safe button; Space cancels and nothing is forgotten.
fn confirmation_focuses_safe_button() -> Result<(), Finding> {
    let window = window(0)?;
    forget_dialog(&window);
    let (hits, bump) = counter();
    window.global::<SwitcherState>().on_forget_confirmed(bump);
    pump(300);
    press(&window, " ");
    pump(200);
    expect(
        !window.global::<SwitcherState>().get_forget_open(),
        "Space on the opened confirmation did not cancel it",
    )?;
    expect(
        hits.get() == 0,
        "Space on the opened confirmation forgot the coordinator",
    )
}

/// Return in the wizard's name field goes to the next step.
fn wizard_name_accepts_return() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 1, 0);
    pump(300);
    press(&window, Key::Return);
    pump(200);
    expect(
        window.global::<WizardState>().get_step() == 2,
        "Return in the name field did not go to the next step",
    )
}

/// Return in "Add a coordinator" connects when it can.
fn add_connects_on_return() -> Result<(), Finding> {
    let window = window(0)?;
    add_coordinator_link(&window);
    let (hits, bump) = counter();
    window.global::<AddState>().on_connect(bump);
    pump(300);
    press(&window, Key::Return);
    pump(200);
    expect(hits.get() == 1, "Return did not connect")
}

/// A click on the backdrop closes the pairing dialog and "Add a coordinator".
fn backdrop_closes_pair_and_add() -> Result<(), Finding> {
    let pair = window(0)?;
    pair_at(&pair, 0, 1);
    let (pair_hits, bump) = counter();
    pair.global::<PairState>().on_close_requested(bump);
    pump(300);
    click(&pair, 5.0, 5.0);
    expect(
        pair_hits.get() == 1,
        "the backdrop does not close the pairing dialog",
    )?;
    let add = window(0)?;
    add_coordinator_link(&add);
    let (add_hits, bump) = counter();
    add.global::<AddState>().on_close_requested(bump);
    pump(300);
    click(&add, 5.0, 5.0);
    expect(
        add_hits.get() == 1,
        "the backdrop does not close \"Add a coordinator\"",
    )?;
    // With the focus on a control inside the dialog the first click closes too: the overlay's
    // focus scope covers the backdrop and must not take the press to move the focus.
    let inner = window(0)?;
    pair_at(&inner, 0, 1);
    let (inner_hits, bump) = counter();
    inner.global::<PairState>().on_close_requested(bump);
    pump(300);
    press(&inner, Key::Tab);
    pump(100);
    click(&inner, 5.0, 5.0);
    expect(
        inner_hits.get() == 1,
        "with a control inside focused, the first click on the backdrop did not close the pairing dialog",
    )
}

/// The Wi-Fi hint depends on whether this window manages a remote coordinator, and the
/// lifetime line is the app's text.
fn pair_hints() -> Result<(), Finding> {
    let window = window(0)?;
    pair_at(&window, 0, 1);
    pump(300);
    expect(
        !labelled(
            &window,
            "Your phone must be on the same Wi-Fi as this computer.",
        )
        .is_empty(),
        "the local pairing dialog lost its Wi-Fi hint",
    )?;
    expect(
        !labelled(&window, &validity_text(Duration::from_secs(180))).is_empty(),
        "the pairing dialog does not show how long the code works",
    )?;
    window.global::<ShellState>().set_remote(true);
    pump(300);
    expect(
        !labelled(
            &window,
            "Your phone must be able to reach the network of this coordinator.",
        )
        .is_empty(),
        "the remote pairing dialog keeps the Wi-Fi hint",
    )?;
    let wizard = ui_text("wizard.slint")?;
    expect(
        wizard.contains("Start when I log in") && !wizard.contains("Platform.os"),
        "the login option's text depends on the platform",
    )
}

/// The sidebar tabs report their selection and their counts in words, wide and narrow.
fn sidebar_tabs_expose_state() -> Result<(), Finding> {
    let frame = ui_text("frame.slint")?;
    expect(
        frame.contains("accessible-item-selected")
            && !frame.contains("accessible-checked: root.on"),
        "the sidebar tabs do not use the selected state of a tab",
    )?;
    for size in [(1180_u32, 760_u32), (640, 480)] {
        let window = sized_window(size)?;
        for (name, words) in [("Devices", "2 devices"), ("Jobs", "3 jobs")] {
            expect(
                labelled(&window, name)
                    .iter()
                    .any(|tab| tab.accessible_description().as_deref() == Some(words)),
                &format!("the {name} tab does not say \"{words}\""),
            )?;
        }
    }
    Ok(())
}
