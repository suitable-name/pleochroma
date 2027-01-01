//! What every screen of the harness must show. A picture is for looking at; this list is what the
//! run asserts about it, through the window's accessible names (the texts and the controls the
//! screen is about), never through pixels. A screen with no entry here is a finding of its own
//! (`screens_list_what_they_show`), so a new screen cannot be added without saying what it shows.

use super::{LONG_BANNER, dialogs::COPY_PROBLEM, gui_parts::labelled};
use pleochroma_worker::gui::app::AppWindow;
use uiprobe::prelude::Finding;

/// The accessible names the screen `name` must show once it is set up and its popup is open.
/// `None` for a name that is not a screen.
pub fn labels(name: &str) -> Option<Vec<String>> {
    let own = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let found = match name {
        "overview" | "shell_starting" | "shell_stopped" | "shell_problem" => own(&["Overview"]),
        "devices" => own(&["Devices"]),
        "render_computers" | "render_add_dialog" => own(&["Render computers"]),
        "jobs" => own(&["Jobs"]),
        "library" | "library_rendering_only" => own(&["Library"]),
        "log" => own(&["Log"]),
        "tools" => own(&["Tools"]),
        "help_another_coordinator" => own(&["Help another coordinator"]),
        "monitor_overview" => own(&["Overview", "Managing Garage coordinator remotely · Monitor"]),
        "monitor_devices" => own(&["Devices", "Managing Garage coordinator remotely · Monitor"]),
        "monitor_render_computers" => own(&[
            "Render computers",
            "Managing Garage coordinator remotely · Monitor",
        ]),
        "monitor_jobs" => own(&["Jobs", "Managing Garage coordinator remotely · Monitor"]),
        "monitor_library" => own(&["Library", "Managing Garage coordinator remotely · Monitor"]),
        "monitor_settings" => own(&["Settings", "Managing Garage coordinator remotely · Monitor"]),
        name if name.starts_with("settings_") => own(&["Settings"]),
        "banner_warning_long" | "banner_problem_long" => own(&["Overview", LONG_BANNER]),
        "shader_cache_building" => own(&["Shader cache: Building shader cache, 12 of 40"]),
        "wizard_start" => wizard(1, "Start"),
        "wizard_name" => wizard(2, "Name"),
        "wizard_library" | "wizard_library_folder" | "wizard_library_error" => wizard(3, "Library"),
        "wizard_network" => wizard(4, "Network"),
        "wizard_rendering" => wizard(5, "Rendering"),
        "wizard_done" | "wizard_done_error" => wizard(6, "Done"),
        "wizard_monitor_done" => wizard(2, "Done"),
        "pair_phone" => pair("Connect a phone", "Waiting for your phone…"),
        "pair_computer" | "pair_copied" => {
            pair("Connect a computer", "Waiting for the other computer…")
        }
        "pair_notice" => {
            let mut all = pair("Connect a computer", "Waiting for the other computer…");
            all.push(COPY_PROBLEM.to_owned());
            all
        }
        "pair_paired" => pair("Connect a phone", "Paired"),
        "pair_removed" => pair("Connect a phone", "Access removed"),
        "pair_expired" | "pair_paused" => pair(
            "Connect a phone",
            if name == "pair_paused" {
                "Code paused"
            } else {
                "Code expired"
            },
        ),
        "pair_computer_expired" => pair("Connect a computer", "Code expired"),
        "pair_making" => pair("Connect a phone", "Making a code…"),
        "pair_problem" => pair("Connect a phone", "No code"),
        "add_coordinator_link"
        | "add_coordinator_code"
        | "add_coordinator_refused"
        | "add_coordinator_error"
        | "add_coordinator_busy" => own(&["Add a coordinator"]),
        "switcher" | "switcher_many" => own(&["Add a coordinator…", "Studio coordinator"]),
        "forget_dialog" => own(&["Disconnect Garage coordinator"]),
        "devices_rename_dialog" => own(&["Devices", "Rename device", "Device name"]),
        "devices_remove_dialog" => own(&["Devices", "Remove access for Anna's phone?"]),
        "jobs_cancel_dialog" => own(&["Jobs", "Cancel \"Final render\"?"]),
        "jobs_delete_dialog" => own(&["Jobs", "Delete \"Test\"?"]),
        "more_menu" | "more_menu_remote" => own(&["Quit"]),
        _ => return None,
    };
    Some(found)
}

/// The names of the first-run wizard on its step number `number` (1 based) called `label`.
fn wizard(number: u32, label: &str) -> Vec<String> {
    vec![
        "First-run setup".to_owned(),
        format!("Step {number}, {label}, current step"),
    ]
}

/// The names of the pairing dialog called `title` with the footer line `status`.
fn pair(title: &str, status: &str) -> Vec<String> {
    vec![title.to_owned(), format!("Status: {status}")]
}

/// A finding for every name of the screen `name` that `window` does not show at `size`.
pub fn check(name: &str, window: &AppWindow, size: (u32, u32)) -> Result<(), Finding> {
    let Some(wanted) = labels(name) else {
        return Err(Finding::simple(
            "expected",
            format!("{name}: the screen has no entry in expected.rs"),
        ));
    };
    for label in wanted {
        if labelled(window, &label).is_empty() {
            return Err(Finding::simple(
                "expected",
                format!(
                    "{name} at {} x {}: nothing on screen is named {label}",
                    size.0, size.1
                ),
            ));
        }
    }
    Ok(())
}
