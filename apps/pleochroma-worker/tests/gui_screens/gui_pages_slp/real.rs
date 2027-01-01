//! Window checks that run the real Settings page (wired to a fake coordinator) and the shared
//! parts of its sections.

use super::support::{click_field, field_value, press, running, settings_page, type_text};
use crate::{
    SCALE,
    gui_parts::{expect, labelled, until, window},
};
use pleochroma_worker::gui::{
    app::{ActiveBackend, AppWindow, DeviceRowData, DevicesState, SettingsState},
    pages::settings,
};
use slint::{ComponentHandle, platform::Key};
use uiprobe::{ElementHandle, prelude::*, screenshot};

/// The window width of the minimum-size checks.
const WIDTH: f32 = 640.0;

/// A window on the Settings page, wired to a fake coordinator, showing section `section`.
fn real_settings(section: i32) -> Result<AppWindow, Finding> {
    let window = window(5)?;
    let active = ActiveBackend::new(running(|_| {}));
    settings::wire(&window, &active);
    window.global::<SettingsState>().set_section(section);
    pump(200);
    Ok(window)
}

/// Brings `window` to 640 x 760: the minimum width, tall enough that the whole section is in
/// view (below the fold of 640 x 480 the window check does not find a control).
fn narrow_and_tall(window: &AppWindow) {
    screenshot::set_window_size(window.window(), (640, 760), SCALE);
    pump(300);
}

/// A port the page refuses goes back to the stored value through the page's own answer
/// (`finish` counts every outcome in `commit-seq`), not through a handler of the check.
pub(super) fn refused_text_is_restored_by_the_page() -> Result<(), Finding> {
    let window = real_settings(1)?;
    let state = window.global::<SettingsState>();
    let stored = state.get_port();
    let turn = state.get_commit_seq();
    click_field(&window, "Port")?;
    type_text(&window, "abc");
    press(&window, Key::Return);
    until("the page answered the refused port", || {
        state.get_commit_seq() != turn
    })?;
    pump(200);
    expect(
        !state.get_error().is_empty(),
        "the refused port gave no reason",
    )?;
    expect(
        field_value(&window, "Port").as_deref() == Some(stored.as_str()),
        "a refused port stayed in the field instead of the stored value",
    )
}

/// The stepper whose first step has a long text ("This computer only") is as wide as
/// that text needs: the text is not cut to the width of a plain stepper.
pub(super) fn stepper_fits_its_longest_text() -> Result<(), Finding> {
    let window = real_settings(3)?;
    let state = window.global::<SettingsState>();
    state.set_interactive_workers(0);
    state.set_cpu_threads(0);
    narrow_and_tall(&window);
    let width_of = |label: &str| -> Result<f32, Finding> {
        labelled(&window, label)
            .first()
            .map(|cell| cell.size().width)
            .ok_or_else(|| Finding::simple("pages", format!("no stepper shows \"{label}\"")))
    };
    // The shown text sits between the two buttons: the stepper is its width plus 66 px of
    // buttons and dividers, and the stepper is the text's width plus 82 px of chrome, so a
    // text needs `shown - 16` px. The two steppers of this section hold "This computer only"
    // (18 characters) and "Automatic" (9) as their first step; a stepper that fits its longest
    // text is far wider for the first than for the second. A stepper cut to a fixed width, or
    // one without the probe of its zero text, is not.
    let long = width_of("Render computers for live preview: This computer only")? - 16.0;
    let short = width_of("CPU threads: Automatic")? - 16.0;
    expect(
        long >= 1.5 * short,
        "the stepper cuts its longest text: its text room is not that of 18 characters",
    )
}

/// The port chips of the Network section and the labelled rows of the Tools page are the
/// kit's and the pages' shared parts, not copies of them.
pub(super) fn chips_and_rows_are_shared_parts() -> Result<(), Finding> {
    let window = real_settings(1)?;
    let chips = ElementHandle::find_by_element_type_name(&window, "KitChip").count();
    expect(
        chips >= 3,
        "the port chips of the Network section are not the kit's chip",
    )?;
    expect(
        ElementHandle::find_by_element_type_name(&window, "PortChip").count() == 0,
        "the Network section still draws a chip of its own",
    )?;
    let tools = crate::gui_parts::window(8)?;
    let rows = ElementHandle::find_by_element_type_name(&tools, "FormRow").count();
    expect(
        rows >= 6,
        "the Tools page does not build its rows from the shared form row",
    )?;
    expect(
        ElementHandle::find_by_element_type_name(&tools, "ToolRow").count() == 0,
        "the Tools page still has a row of its own",
    )
}

/// At the minimum width the buttons of the data folder card stay inside the page, the
/// two that open and reset it in one row and the third in a row of its own.
pub(super) fn data_folder_buttons_stay_inside() -> Result<(), Finding> {
    let window = real_settings(4)?;
    window
        .global::<SettingsState>()
        .set_data_folder_custom(true);
    narrow_and_tall(&window);
    for name in [
        "Open data folder",
        "Back to the default folder",
        "Use an existing coordinator folder\u{2026}",
    ] {
        let found = labelled(&window, name);
        expect(!found.is_empty(), "a data folder button is not drawn")?;
        for button in found {
            let right = button.absolute_position().x + button.size().width;
            expect(
                right <= WIDTH - 24.0,
                "a data folder button reaches past the page at the minimum window size",
            )?;
        }
    }
    Ok(())
}

/// A section tab is as wide as its text needs (the tab row takes the text plus 16 px),
/// so no tab text is cut at the minimum window.
pub(super) fn tabs_are_as_wide_as_their_text() -> Result<(), Finding> {
    let (window, _, _) = settings_page(0)?;
    screenshot::set_window_size(window.window(), (640, 480), SCALE);
    pump(300);
    // 13 px text: no character is narrower than 5 px, and the tab adds 16 px.
    for (name, least) in [
        ("General", 51.0),
        ("Network", 51.0),
        ("Security", 56.0),
        ("Performance", 71.0),
        ("Storage", 51.0),
        ("Advanced", 56.0),
    ] {
        let widest = labelled(&window, name)
            .iter()
            .map(|tab| tab.size().width)
            .fold(0.0_f32, f32::max);
        expect(
            widest >= least,
            "a section tab is narrower than its text needs",
        )?;
    }
    Ok(())
}

/// The CONNECTION column of the Devices table is always drawn, also at the minimum
/// window (the branch that could hide it is gone).
pub(super) fn connection_column_is_always_drawn() -> Result<(), Finding> {
    let window = window(1)?;
    window
        .global::<DevicesState>()
        .set_devices(crate::model(vec![DeviceRowData {
            name: crate::s("Phone"),
            ..DeviceRowData::default()
        }]));
    screenshot::set_window_size(window.window(), (640, 480), SCALE);
    pump(300);
    expect(
        !labelled(&window, "CONNECTION").is_empty(),
        "the CONNECTION column is not drawn at the minimum window size",
    )
}
