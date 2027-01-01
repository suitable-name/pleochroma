//! Saves a pattern to its original material or guarded stone target.

use crate::gui::messages::MessageKind;
use super::{
    actions::{apply, close, notify},
    entry::MaterialPatternApply,
    rename,
    session::{Host, with_session},
    view,
};
use crate::{
    ColorPatternModel, MainWindow,
    gui::{messages::tell_in, tutorial_events::raise},
};
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::{
    color_pattern::{session::PatternAction, text},
    guide::viewing_events as events,
};
use slint::ComponentHandle;

/// What a save that is under way has to know of the editor it came from.
struct Stored {
    pattern: ColorPattern,
    name: String,
    stone: bool,
    targets_design: bool,
    watermelon: bool,
}

/// What follows the answer of a port.
#[derive(Debug, PartialEq, Eq)]
enum AfterStore {
    /// Nothing was stored: the window stays and says why.
    Stay(String),
    /// The stone had the pattern already: the window only closes.
    Close,
    /// Stored: the cutter is told and the window closes.
    TellAndClose,
}

fn after_store(result: Result<bool, String>) -> AfterStore {
    match result {
        Err(error) => AfterStore::Stay(error),
        Ok(false) => AfterStore::Close,
        Ok(true) => AfterStore::TellAndClose,
    }
}

/// What the cutter is told after a store: the pattern of the material, of the stone, or one
/// that was only shown on a preview.
fn stored_message(stone: bool, targets_design: bool, name: &str) -> (String, MessageKind) {
    if !stone {
        (text::saved_to_material(name), MessageKind::Success)
    } else if targets_design {
        (text::SAVED_TO_STONE.to_owned(), MessageKind::Success)
    } else {
        (text::SHOWN_ON_PREVIEW.to_owned(), MessageKind::Info)
    }
}

/// The lesson events of a store, in order: none for a preview, which writes nothing.
fn stored_events(stone: bool, targets_design: bool, watermelon: bool) -> Vec<&'static str> {
    if stone && !targets_design {
        return Vec::new();
    }
    let mut raised = vec![events::PATTERN_SAVED];
    if watermelon {
        raised.push(events::PATTERN_WATERMELON_SAVED);
    }
    raised
}

/// Save (and Done): stores the pattern the session validated, then closes the window.
pub(super) fn store_pattern(host: &Host) {
    if host.window.global::<ColorPatternModel>().get_saving() {
        return;
    }
    rename::settle_typed(host);
    // Ctrl+S or another route must not pass a button that is off.
    if with_session(host, |session| !view::save_refusal(session).is_empty()).unwrap_or(false) {
        return;
    }
    let Some(outcome) = apply(host, PatternAction::Save) else {
        return;
    };
    let watermelon = outcome.save_event == Some(events::PATTERN_WATERMELON_SAVED);
    let Some(pattern) = outcome.save else {
        return;
    };
    let job = with_session(host, |session| {
        (
            session.id,
            session.material_name.clone(),
            session.stone_apply.clone(),
            session.material_apply.clone(),
            session.targets_design,
        )
    });
    let Some((session, name, stone_apply, material_apply, targets_design)) = job else {
        return;
    };
    let stored = Stored {
        pattern,
        name,
        stone: stone_apply.is_some(),
        targets_design,
        watermelon,
    };
    // The port owns the identity check and undoable edit. Call it with no session borrow.
    if let Some(port) = stone_apply {
        let result = port(&stored.pattern);
        finish_store(host, &stored, result);
    } else if let Some(port) = material_apply {
        store_to_material(host, session, stored, &*port);
    } else {
        let error = "This color pattern no longer has a saved target.".to_owned();
        finish_store(host, &stored, Err(error));
    }
}

/// Hands the pattern to the material's port, which answers when the library has written. Until
/// then the window says that it is saving.
fn store_to_material(host: &Host, session: u64, stored: Stored, port: &MaterialPatternApply) {
    host.window.global::<ColorPatternModel>().set_saving(true);
    let slot = host.slot.clone();
    let pattern = stored.pattern.clone();
    port(
        &pattern,
        Box::new(move |ui: &MainWindow, result: Result<bool, String>| {
            // The window outlives its editors, so this comes first whatever is open.
            slot.on_host(|host| host.window.global::<ColorPatternModel>().set_saving(false));
            match slot.host_of(session) {
                Some(host) => finish_store(&host, &stored, result),
                None => tell_without_editor(ui, &stored.name, result),
            }
        }),
    );
}

/// The outcome of a save whose editor is closed.
fn tell_without_editor(ui: &MainWindow, name: &str, result: Result<bool, String>) {
    match result {
        Ok(true) => {
            let (message, kind) = stored_message(false, false, name);
            tell_in(ui, &message, kind);
        }
        Ok(false) => {}
        Err(error) => tell_in(ui, &error, MessageKind::Error),
    }
}

/// What the editor does with the answer of its port.
fn finish_store(host: &Host, stored: &Stored, result: Result<bool, String>) {
    let next = after_store(result);
    if let AfterStore::Stay(error) = &next {
        notify(host, error, MessageKind::Error);
        return;
    }
    with_session(host, |session| {
        session.core.saved(&stored.pattern);
        if !stored.stone {
            session.note = None;
        }
    });
    let main = host.main.upgrade();
    // The sentence outlives this window, so it closes first.
    close(host);
    if next == AfterStore::TellAndClose
        && let Some(ui) = main
    {
        let (message, kind) = stored_message(stored.stone, stored.targets_design, &stored.name);
        tell_in(&ui, &message, kind);
        for event in stored_events(stored.stone, stored.targets_design, stored.watermelon) {
            raise(&ui, event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AfterStore, MessageKind, after_store, events, stored_events, stored_message, with_session,
    };
    use crate::{MessageModel, gui::color_pattern::test_host};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;
    use std::rc::Rc;

    #[test]
    fn a_preview_is_never_reported_as_saved() {
        let material = "Saved the color pattern of 'Ametrine'.".to_owned();
        assert_eq!(
            stored_message(false, false, "Ametrine"),
            (material, MessageKind::Success)
        );
        assert_eq!(
            stored_message(true, true, "x"),
            (
                "Saved the color pattern to this stone.".to_owned(),
                MessageKind::Success
            )
        );
        assert_eq!(
            stored_message(true, false, "x"),
            (
                "The pattern is shown on this preview. It is not saved.".to_owned(),
                MessageKind::Info
            )
        );
        let saved = vec![events::PATTERN_SAVED];
        let both = vec![events::PATTERN_SAVED, events::PATTERN_WATERMELON_SAVED];
        assert_eq!(stored_events(false, false, false), saved);
        assert_eq!(stored_events(false, false, true), both);
        assert_eq!(stored_events(true, true, false), saved);
        assert_eq!(stored_events(true, false, false), [] as [&str; 0]);
        assert_eq!(stored_events(true, false, true), [] as [&str; 0]);
    }

    #[test]
    fn a_stored_pattern_is_told_in_the_main_window() {
        on_ui_thread(|| {
            let done = |answer: Result<bool, String>| {
                let t = test_host::open(test_host::solved_session());
                with_session(&t.host, |session| {
                    session.stone_apply = Some(Rc::new(move |_| answer.clone()));
                    session.targets_design = true;
                });
                t.model().invoke_save();
                t
            };
            let open = |t: &test_host::TestHost| with_session(&t.host, |_| ()).is_some();
            let window_text = |t: &test_host::TestHost| {
                t.host.window.global::<MessageModel>().get_text().to_string()
            };

            let t = done(Ok(true));
            assert_eq!(
                t.main().get_toast_message(),
                "Saved the color pattern to this stone."
            );
            assert!(!open(&t));
            assert_eq!(window_text(&t), "");

            let t = done(Ok(false));
            assert!(!t.main().get_toast_visible());
            assert!(!open(&t));

            let t = done(Err("The stone changed.".to_owned()));
            assert_eq!(window_text(&t), "The stone changed.");
            assert_eq!(t.host.window.global::<MessageModel>().get_kind(), "error");
            assert!(open(&t));
            assert!(!t.main().get_toast_visible());
        });
    }

    /// Pins: the window stays with the sentence when nothing was stored, only closes when there
    /// was nothing to store, and tells and closes after a save.
    #[test]
    fn a_stored_pattern_closes_its_window_only_when_it_was_stored() {
        assert_eq!(
            after_store(Err("no".into())),
            AfterStore::Stay("no".to_owned())
        );
        assert_eq!(after_store(Ok(false)), AfterStore::Close);
        assert_eq!(after_store(Ok(true)), AfterStore::TellAndClose);
    }
}
