//! Window checks of the text fields and dialogs of Settings.

use super::support::{click_last, press, settings_page, type_text, value_of};
use crate::{
    click_label,
    gui_parts::{expect, labelled},
    model, s,
};
use pleochroma_worker::gui::app::{AccessRowData, AppWindow, SettingsState};
use slint::{ComponentHandle, platform::Key};
use std::{cell::RefCell, rc::Rc};
use uiprobe::{ElementHandle, prelude::*};

/// Focusing a text field and leaving it unchanged does not commit.
pub(super) fn unchanged_text_commits_nothing() -> Result<(), Finding> {
    let (window, _, texts) = settings_page(0)?;
    window.global::<SettingsState>().set_name("Studio".into());
    pump(100);
    click_label(&window, "Coordinator name")?;
    click_label(&window, "Network")?;
    expect(
        texts.borrow().is_empty(),
        "leaving a field with its text unchanged committed it",
    )
}

/// Text typed into a field is committed when a section tab is pressed, before the
/// section (and the field) is gone.
pub(super) fn pending_text_is_committed() -> Result<(), Finding> {
    let (window, _, texts) = settings_page(0)?;
    window.global::<SettingsState>().set_name("Studio".into());
    pump(100);
    click_label(&window, "Coordinator name")?;
    type_text(&window, "X");
    click_label(&window, "Network")?;
    let sent = texts.borrow().clone();
    expect(
        sent.len() == 1 && sent[0].0 == "name" && sent[0].1.contains('X'),
        "the typed text was dropped when the section changed",
    )
}

/// After a refused commit the field shows the stored value again, and Enter followed by
/// leaving the field commits once.
pub(super) fn refused_text_goes_back() -> Result<(), Finding> {
    let (window, _, texts) = settings_page(0)?;
    let state = window.global::<SettingsState>();
    state.set_name("Studio".into());
    // What the page does with a refusal: say why, and count the outcome.
    state.on_set_text({
        let weak = window.as_weak();
        let texts = texts.clone();
        move |key, value| {
            texts
                .borrow_mut()
                .push((key.to_string(), value.to_string()));
            if let Some(window) = weak.upgrade() {
                let state = window.global::<SettingsState>();
                state.set_error("That is not a name.".into());
                state.set_commit_seq(state.get_commit_seq() + 1);
            }
        }
    });
    pump(100);
    click_label(&window, "Coordinator name")?;
    type_text(&window, "X");
    press(&window, Key::Return);
    expect(
        value_of(&window, "Coordinator name").as_deref() == Some("Studio"),
        "a refused text stayed in the field",
    )?;
    click_label(&window, "Network")?;
    expect(
        texts.borrow().len() == 1,
        "Enter and leaving the field committed twice",
    )
}

/// A backup check that refuses (the Rust side says so) leaves both passwords in place;
/// closing the dialog clears them.
pub(super) fn backup_passwords_are_kept() -> Result<(), Finding> {
    let (window, _, _) = settings_page(5)?;
    let state = window.global::<SettingsState>();
    let runs = Rc::new(RefCell::new(0_u32));
    state.on_run_backup({
        let runs = runs.clone();
        move |_, _, _| *runs.borrow_mut() += 1
    });
    state.set_dialog(1);
    pump(200);
    click_label(&window, "Backup password")?;
    expect(
        state.get_dialog() == 1,
        "the click on the password field closed the backup dialog",
    )?;
    type_text(&window, "short");
    // The button's label is also the default label of the text inside it, which has no enabled
    // state: the state is read from the element that carries one, the button.
    let enabled = |window: &AppWindow| {
        labelled(window, "Choose file and back up")
            .iter()
            .find_map(ElementHandle::accessible_enabled)
    };
    expect(
        enabled(&window) == Some(true),
        "the backup button stayed off",
    )?;
    click_last(&window, "Choose file and back up")?;
    state.set_dialog_error("The password is too short.".into());
    pump(200);
    expect(
        *runs.borrow() == 1,
        "the backup button did not run the backup",
    )?;
    expect(
        enabled(&window) == Some(true),
        "the password was cleared before the check answered",
    )?;
    state.set_dialog(0);
    pump(200);
    state.set_dialog(1);
    pump(200);
    expect(
        enabled(&window) == Some(false),
        "the password stayed after the dialog was closed",
    )
}

/// Remove access of a remote administrator asks first, and only the answer removes it.
pub(super) fn settings_remove_access_asks_first() -> Result<(), Finding> {
    let (window, _, _) = settings_page(2)?;
    let state = window.global::<SettingsState>();
    let fp = "d4".repeat(32);
    state.set_remote_admin(true);
    state.set_remote_admin_active(true);
    state.set_access_rows(model(vec![AccessRowData {
        name: s("Laptop 2"),
        access: s("Full administration"),
        seen: s("Now"),
        online: true,
        admin: true,
        fingerprint: s(&fp),
    }]));
    let removed = Rc::new(RefCell::new(Vec::<String>::new()));
    state.on_remove_access({
        let removed = removed.clone();
        move |fingerprint| removed.borrow_mut().push(fingerprint.to_string())
    });
    pump(200);
    click_label(&window, "Remove")?;
    expect(
        state.get_remove_fp().as_str() == fp && removed.borrow().is_empty(),
        "Remove access did not ask before it removed",
    )?;
    click_last(&window, "Remove access")?;
    expect(
        removed.borrow().as_slice() == [fp],
        "the confirmed removal did not reach the page's callback",
    )
}
