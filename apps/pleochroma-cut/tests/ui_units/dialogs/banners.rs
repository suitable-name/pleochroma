//! The banners under the header: the library session's buttons and lines while the library
//! is tried, and the close button of the settings notice.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, LibrarySessionBannerUnit, LibrarySessionModel,
    SettingsRecoveryBannerUnit, SettingsRecoveryModel, click, exists, find, keys, on_ui_thread,
    pump,
};
use pleochroma_rules::SlintTree;
use slint::ComponentHandle as _;

const EXPORT_FIRST: &str = "Finish the export of the library copy first.";
const WAIT: &str = "Wait until the library was tried.";
const MAKING: &str = "The temporary library is being made.";
const HINT: &str = "Try to open the requested library again.";
const RETRY: &str = "Retry Original Library";
const TEMPORARY: &str = "Use Temporary Library";
const EXPORT: &str = "Export Library Copy...";

/// Puts the banner into one state. The flags, in order: blocked, temporary, restart available,
/// busy, checking, preparing.
fn show(ui: &LibrarySessionBannerUnit, flags: [u8; 6]) {
    let [blocked, temporary, restart, busy, checking, preparing] = flags.map(|flag| flag != 0);
    let model = ui.global::<LibrarySessionModel>();
    model.set_blocked(blocked);
    model.set_temporary(temporary);
    model.set_restart_available(restart);
    model.set_busy(busy);
    model.set_checking(checking);
    model.set_preparing(preparing);
    pump(0);
}

/// Whether the button `label` is enabled, and what it says about itself.
fn button(ui: &LibrarySessionBannerUnit, label: &str) -> (bool, String) {
    let found = find(ui, AccessibleRole::Button, label);
    (
        found.accessible_enabled().unwrap_or(true),
        found
            .accessible_description()
            .map_or_default(String::from),
    )
}

fn press(ui: &LibrarySessionBannerUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(0);
}

#[test]
fn the_settings_banner_has_an_action_or_a_close_button() {
    const NOTE: &str = "Adjusted settings: settings.exposure";
    const CLOSE: &str = "Close This Note";
    const STORES: &str = "Close this note. Adjusted values are then stored; a value that \
                          could not be read stays in the file as it is.";
    on_ui_thread(|| {
        // Actions waited for, busy, notice shown, the note about adjusted settings.
        for (row, (actions, busy, visible, note)) in [
            (false, false, false, NOTE),
            (false, false, true, ""),
            (true, false, true, "x"),
            (false, true, true, "x"),
        ]
        .into_iter()
        .enumerate()
        {
            let ui = SettingsRecoveryBannerUnit::new().expect("the unit is built");
            let model = ui.global::<SettingsRecoveryModel>();
            let dismissed = Calls::<()>::default();
            let sink = dismissed.sink();
            model.on_dismiss(move || sink(()));
            model.set_message("Saving is paused.".into());
            model.set_actions_available(actions);
            model.set_busy(busy);
            model.set_notice_visible(visible);
            model.set_corrections(note.into());
            pump(0);
            let may = !actions && !busy;
            assert_eq!(exists(&ui, CLOSE), may, "row {row}");
            if !may {
                continue;
            }
            assert!(!exists(&ui, "Retry Reading"), "row {row}");
            let said = if note.is_empty() {
                "Close this note."
            } else {
                assert!(exists(&ui, note), "row {row}");
                STORES
            };
            let description = find(&ui, AccessibleRole::Button, CLOSE).accessible_description();
            assert_eq!(description.as_deref(), Some(said), "row {row}");
            keys(&ui, "Tab");
            keys(&ui, "Space");
            pump(0);
            assert_eq!(dismissed.take().len(), 1, "row {row}");
        }
    });
}

#[test]
fn the_banner_offers_the_temporary_library_while_the_original_opens() {
    const OPENING: &str = "Opening the design library at x...";
    const FAILED: &str = "Could not open the design library at x. held";
    const SENTENCE: &str = "A temporary library keeps work for this session. Export a copy \
                            before closing to keep it.";
    on_ui_thread(|| {
        let ui = LibrarySessionBannerUnit::new().expect("the unit is built");
        let model = ui.global::<LibrarySessionModel>();
        let consented = Calls::<()>::default();
        let sink = consented.sink();
        model.on_acknowledge(move || sink(()));

        model.set_message(OPENING.into());
        show(&ui, [1, 0, 0, 0, 1, 0]);
        assert!(exists(&ui, OPENING));
        assert!(exists(&ui, SENTENCE));
        assert_eq!(button(&ui, "Checking..."), (false, WAIT.to_owned()));
        assert!(button(&ui, TEMPORARY).0);
        press(&ui, TEMPORARY);
        assert_eq!(consented.take().len(), 1);

        model.set_checking(false);
        model.set_message(FAILED.into());
        pump(0);
        assert!(exists(&ui, FAILED));
        assert!(button(&ui, RETRY).0);
    });

    let tree = SlintTree::new(&source("ui/components/app/library_session_banner.slint"));
    let kind = (0..tree.blocks().len())
        .find(|&id| {
            tree.bindings(id).iter().any(|binding| {
                binding.name == "text" && binding.value == "LibrarySessionModel.message"
            })
        })
        .map(|id| tree.blocks()[id].kind.clone());
    assert_eq!(kind.as_deref(), Some("LiveText"));
}

#[test]
fn the_banner_shows_a_result_only_when_there_is_one() {
    const DONE: &str = "Exported a library copy to C:/copy.db.";
    const FAILED: &str = "Could not export the temporary library. x";
    on_ui_thread(|| {
        let ui = LibrarySessionBannerUnit::new().expect("the unit is built");
        let model = ui.global::<LibrarySessionModel>();
        pump(0);
        assert!(!exists(&ui, DONE) && !exists(&ui, FAILED));

        model.set_result_ok(true);
        model.set_result(DONE.into());
        pump(0);
        assert!(exists(&ui, DONE));

        model.set_result_ok(false);
        model.set_result(FAILED.into());
        pump(0);
        assert!(exists(&ui, FAILED));
        assert!(!exists(&ui, DONE));
    });
}

#[test]
fn the_banner_waits_while_the_library_is_tried() {
    on_ui_thread(|| {
        let ui = LibrarySessionBannerUnit::new().expect("the unit is built");
        let model = ui.global::<LibrarySessionModel>();
        let retried = Calls::<()>::default();
        let sink = retried.sink();
        model.on_retry(move || sink(()));
        let consented = Calls::<()>::default();
        let sink = consented.sink();
        model.on_acknowledge(move || sink(()));

        // 1: the start is blocked.
        show(&ui, [1, 0, 0, 0, 0, 0]);
        assert!(button(&ui, TEMPORARY).0);
        assert_eq!(button(&ui, RETRY), (true, HINT.to_owned()));
        assert!(!exists(&ui, "Restart"));
        press(&ui, RETRY);
        assert_eq!(retried.take().len(), 1);

        // 2: the original is tried.
        show(&ui, [1, 0, 0, 0, 1, 0]);
        assert_eq!(button(&ui, "Checking..."), (false, WAIT.to_owned()));
        press(&ui, "Checking...");
        assert_eq!(retried.take().len(), 0);
        assert!(button(&ui, TEMPORARY).0);
        press(&ui, TEMPORARY);
        assert_eq!(consented.take().len(), 1);

        // 3: the temporary library, and the original can be opened.
        show(&ui, [0, 1, 1, 0, 0, 0]);
        for label in [EXPORT, RETRY, "Restart"] {
            assert!(button(&ui, label).0, "{label}");
        }

        // 4: an export runs.
        show(&ui, [0, 1, 1, 1, 0, 0]);
        for label in ["Exporting...", RETRY, "Restart"] {
            assert_eq!(button(&ui, label), (false, EXPORT_FIRST.to_owned()), "{label}");
        }

        // 5: the original is tried beside an export that has ended.
        model.set_result("Exported a library copy to x.".into());
        show(&ui, [0, 1, 0, 0, 1, 0]);
        assert!(button(&ui, EXPORT).0);
        assert!(!button(&ui, "Checking...").0);
        assert!(!exists(&ui, "Restart"));
        assert!(exists(&ui, "Exported a library copy to x."));
        assert!(!exists(&ui, "Could not open the design library at y. locked"));
        model.set_original_result("Could not open the design library at y. locked".into());
        pump(0);
        assert!(exists(&ui, "Exported a library copy to x."));
        assert!(exists(&ui, "Could not open the design library at y. locked"));

        // 6: the temporary library is being made.
        show(&ui, [1, 0, 0, 0, 0, 1]);
        assert_eq!(button(&ui, TEMPORARY), (false, MAKING.to_owned()));
        press(&ui, TEMPORARY);
        assert_eq!(consented.take().len(), 0);
        assert!(button(&ui, RETRY).0);
    });
}
