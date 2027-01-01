//! What the gallery's and the presets' callbacks do: opening and closing "Start From...",
//! saving a preset under a name, and deleting one. The vault is the desktop's own; the name checks and the delete plan are the
//! shared ones.

use crate::gui::messages::MessageKind;
use super::{
    actions::{apply, notify, present},
    gallery, rename,
    session::{Host, Session, WeakHostSlot, with_session},
    store::{self, PresetLists},
};
use crate::{
    ColorPatternModel, ColorPatternWindow, MainWindow,
    gui::{
        background::{Asked, Lost, settled},
        messages::tell_in,
        vault_desk,
    },
};
use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::{
    presets::{DeletePlan, delete_plan, suggested_name},
    session::PatternAction,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::rc::Rc;

/// The way back from the library to the window a preset was asked for. The host is found again
/// when the answer lands, so an editor that was closed meanwhile is not touched.
struct PresetWork {
    session: u64,
    slot: WeakHostSlot,
    main: slint::Weak<MainWindow>,
}

impl PresetWork {
    /// Marks the window busy with a preset; `None` while an answer is still out, or without an
    /// open editor.
    fn begin(host: &Host) -> Option<Self> {
        let model = host.window.global::<ColorPatternModel>();
        if model.get_preset_busy() {
            return None;
        }
        let session = with_session(host, |open| open.id)?;
        model.set_preset_busy(true);
        Some(Self {
            session,
            slot: host.slot.clone(),
            main: host.main.clone(),
        })
    }

    /// Ends the work on `window`, which outlives its editors, and finds who the answer is for:
    /// the host while that editor is open, and the main window. `None` without a main window.
    fn land(self, window: &ColorPatternWindow) -> Option<(Option<Rc<Host>>, MainWindow)> {
        window.global::<ColorPatternModel>().set_preset_busy(false);
        let main = self.main.upgrade()?;
        Some((self.slot.host_of(self.session), main))
    }
}

/// "Start From...": opens the gallery.
pub(super) fn open_gallery(host: &Host) {
    rename::settle_typed(host);
    let _ = apply(host, PatternAction::OpenGallery);
    gallery::push(host);
    present(host);
}

/// Closes the gallery.
pub(super) fn close_gallery(host: &Host) {
    let _ = apply(host, PatternAction::CloseGallery);
    present(host);
}

/// The × of a preset tile, addressed by the preset's stored name `key` (never a tile index, so a
/// list that changed cannot make it delete another preset). A saved preset and a damaged one
/// first show what will happen and wait for [`preset_delete_confirmed`]; a newer one only shows
/// why it is kept.
pub(super) fn preset_delete(host: &Host, key: &str) {
    let Some(plan) = with_session(host, |session| {
        delete_plan(&session.saved_presets, &session.unreadable_presets, key)
    }) else {
        return;
    };
    match plan {
        DeletePlan::Missing => {}
        DeletePlan::BuiltIn => notify(host, "A built-in preset cannot be deleted.", MessageKind::Warning),
        DeletePlan::Confirm(prompt) | DeletePlan::Refused(prompt) => {
            with_session(host, |session| session.core.set_delete_prompt(prompt));
            present(host);
        }
    }
}

/// The delete bar's Delete: removes the preset it named.
pub(super) fn preset_delete_confirmed(host: &Host) {
    if host.window.global::<ColorPatternModel>().get_preset_busy() {
        return;
    }
    let name = with_session(host, answered_delete).flatten();
    if let Some(name) = name {
        delete_stored_preset(host, &name);
    } else {
        present(host);
    }
}

/// The delete question was answered with Delete: the stored name of the preset when the question
/// may delete it. The question is closed either way.
fn answered_delete(session: &mut Session) -> Option<String> {
    let name = session
        .core
        .delete_prompt()
        .filter(|prompt| prompt.can_delete)
        .map(|prompt| prompt.name.clone());
    session.core.clear_delete_prompt();
    name
}

/// The delete bar's Cancel or Close.
pub(super) fn preset_delete_cancelled(host: &Host) {
    with_session(host, |session| session.core.clear_delete_prompt());
    present(host);
}

/// Deletes the stored preset `name` and shows the gallery again with the lists as they are now.
fn delete_stored_preset(host: &Host, name: &str) {
    let Some(work) = PresetWork::begin(host) else {
        return;
    };
    let name = name.to_owned();
    let deleted = name.clone();
    vault_desk::write(
        &host.window,
        move |vault| {
            vault.write(|db| {
                store::delete_and_reload(db, &deleted).map_err(|error| format!("{error:#}"))
            })
        },
        move |window, answer| {
            if let Some((host, main)) = work.land(window) {
                land_deleted(host.as_deref(), &main, &name, answer);
            }
        },
    );
}

/// A sentence about a preset: in the editor that asked while it is open, else in the main
/// window.
fn tell(host: Option<&Host>, main: &MainWindow, text: &str, kind: MessageKind) {
    match host {
        Some(host) => notify(host, text, kind),
        None => tell_in(main, text, kind),
    }
}

/// The answer of a delete: the lists of the editor that asked, while it is open, and the
/// sentence either way. The sentence tells whether the library still held the preset.
fn land_deleted(
    host: Option<&Host>,
    main: &MainWindow,
    name: &str,
    answer: Result<Result<(bool, PresetLists), String>, Lost>,
) {
    match settled(answer, "The preset could not be deleted") {
        Ok((deleted, (presets, unreadable))) => {
            if let Some(host) = host {
                with_session(host, |session| {
                    session.saved_presets = presets;
                    session.unreadable_presets = unreadable;
                    session.core.clear_delete_prompt();
                });
                gallery::push(host);
                present(host);
            }
            let text = if deleted {
                format!("Deleted the preset '{name}'.")
            } else {
                format!("The preset '{name}' was already gone.")
            };
            tell(host, main, &text, MessageKind::Info);
        }
        Err(text) => tell(host, main, &text, MessageKind::Error),
    }
}

/// "Save Current...": opens the name field with a suggestion.
pub(super) fn save_preset(host: &Host) {
    rename::settle_typed(host);
    let _ = apply(host, PatternAction::SavePreset);
    let suggestion = with_session(host, |session| {
        suggested_name(session.core.pattern(), &session.saved_presets)
    });
    if let Some(name) = suggestion {
        host.window
            .global::<ColorPatternModel>()
            .set_preset_name(name.into());
    }
    present(host);
}

/// The name field's Save (or Enter): the shared session checks the name against the stored
/// presets as they are now; an accepted name is written to the vault.
pub(super) fn preset_name_committed(host: &Host, name: &str) {
    let name = name.trim().to_owned();
    let Some(work) = PresetWork::begin(host) else {
        return;
    };
    vault_desk::read(
        &host.window,
        Asked::always(),
        |vault| vault.read(read_lists),
        move |window, answer| {
            if let Some((host, _)) = work.land(window) {
                land_name_check(host.as_deref(), &name, answer);
            }
        },
    );
}

/// The stored presets as the name check needs them.
fn read_lists(db: &Database) -> Result<PresetLists, String> {
    store::preset_lists(db).map_err(|error| format!("{error:#}"))
}

/// What an answer of the library leads to.
#[derive(Debug, PartialEq)]
enum NameStep {
    /// The field shows why.
    Refused,
    /// Write this pattern.
    Store(Box<ColorPattern>),
    /// The gallery is closed: say it.
    Tell(String),
}

/// A name the library could not take: the field opens again with `reason`.
fn not_stored(session: &mut Session, reason: String) -> NameStep {
    session
        .core
        .preset_not_stored(reason)
        .map_or(NameStep::Refused, NameStep::Tell)
}

/// What the read of the stored presets leads to.
fn check_name(
    session: &mut Session,
    lists: Result<PresetLists, String>,
    name: &str,
    now_ms: f64,
) -> NameStep {
    let (saved, unreadable) = match lists {
        Ok(lists) => lists,
        Err(reason) => return not_stored(session, reason),
    };
    session.saved_presets = saved;
    session.unreadable_presets = unreadable;
    let action = PatternAction::PresetNameCommitted(name.to_owned());
    match session.apply(action, now_ms).message {
        Some(_) if session.core.gallery_open() => NameStep::Refused,
        Some(message) => NameStep::Tell(message),
        None => NameStep::Store(Box::new(session.core.pattern().clone())),
    }
}

/// What the write leads to; `None`: the preset is stored.
fn take_saved(session: &mut Session, written: Result<PresetLists, String>) -> Option<NameStep> {
    match written {
        Ok((saved, unreadable)) => {
            session.saved_presets = saved;
            session.unreadable_presets = unreadable;
            None
        }
        Err(reason) => Some(not_stored(session, reason)),
    }
}

/// Does in the open editor what `step` says. No borrow of the session may be held.
fn take_step(host: &Host, name: &str, step: NameStep) {
    match step {
        NameStep::Refused => present(host),
        NameStep::Tell(text) => {
            present(host);
            notify(host, &text, MessageKind::Error);
        }
        NameStep::Store(pattern) => store_named_preset(host, name.to_owned(), *pattern),
    }
}

/// The stored presets are here: the shared session checks `name` against them, and an accepted
/// name is written.
pub(super) fn land_name_check(
    host: Option<&Host>,
    name: &str,
    answer: Result<Result<PresetLists, String>, Lost>,
) {
    let Some(host) = host else {
        return;
    };
    let lists = settled(answer, "The preset could not be saved");
    let now_ms = host.now_ms();
    let step = with_session(host, |session| check_name(session, lists, name, now_ms));
    if let Some(step) = step {
        take_step(host, name, step);
    }
}

/// Asks the library to write the accepted preset.
fn store_named_preset(host: &Host, name: String, pattern: ColorPattern) {
    let Some(work) = PresetWork::begin(host) else {
        return;
    };
    let written = name.clone();
    vault_desk::write(
        &host.window,
        move |vault| {
            vault.write(|db| {
                write_preset(db, &written, &pattern).map_err(|error| format!("{error:#}"))
            })
        },
        move |window, answer| {
            if let Some((host, main)) = work.land(window) {
                land_saved(host.as_deref(), &main, &name, answer);
            }
        },
    );
}

/// The answer of a preset write, like [`land_deleted`]. After a failure the name field opens
/// again for another try.
fn land_saved(
    host: Option<&Host>,
    main: &MainWindow,
    name: &str,
    answer: Result<Result<PresetLists, String>, Lost>,
) {
    let written = settled(answer, "The preset could not be saved");
    let saved = format!("Saved the preset '{name}'.");
    let Some(host) = host else {
        match written {
            Ok(_) => tell(None, main, &saved, MessageKind::Success),
            Err(text) => tell(None, main, &text, MessageKind::Error),
        }
        return;
    };
    match with_session(host, |session| take_saved(session, written)) {
        Some(None) => {
            gallery::push(host);
            present(host);
            notify(host, &saved, MessageKind::Success);
        }
        Some(Some(step)) => take_step(host, name, step),
        None => {}
    }
}

/// Writes the accepted preset (the session has asked before a stored one is replaced) and
/// returns the presets as they are now.
fn write_preset(db: &Database, name: &str, pattern: &ColorPattern) -> anyhow::Result<PresetLists> {
    if store::preset_conflict(db, name)?.is_some() {
        store::replace_preset(db, name, pattern)?;
    } else {
        store::save_preset(db, name, pattern)?;
    }
    store::preset_lists(db)
}

/// The name field was edited: what was refused before no longer stands.
pub(super) fn preset_name_edited(host: &Host) {
    with_session(host, |session| session.core.preset_name_edited());
    present(host);
}

/// The name field's Cancel.
pub(super) fn preset_name_cancelled(host: &Host) {
    let _ = apply(host, PatternAction::PresetNameCancelled);
    present(host);
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            store_tests::{db, solved},
            test_host,
        },
        NameStep, Session, answered_delete, check_name, gallery, land_deleted, land_name_check,
        land_saved, store, take_saved, with_session, write_preset,
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::material::pattern::OwnColor;
    use pleochroma_editor::color_pattern::session::PatternAction;
    use crate::{MainWindow, MessageModel, gui::{background::Lost, messages::dismiss_test_window}};
    use pleochroma_cut_core::material::pattern::TemplateId;
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::color_pattern::presets::{PresetDeletePrompt, PresetState};
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    use slint::{ComponentHandle, Model};

    fn shown(ui: &MainWindow) -> (String, String) {
        let model = ui.global::<MessageModel>();
        (model.get_text().to_string(), model.get_kind().to_string())
    }

    fn told(text: &str, kind: &str) -> (String, String) {
        (text.to_owned(), kind.to_owned())
    }

    /// Pins: without the editor an answer is still told in the main window, a loss too, and a
    /// name check says nothing; a preset written twice under one name is one preset.
    #[test]
    fn a_preset_answer_reaches_the_window_it_was_asked_from() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window is built");
            let deleted = [
                (
                    Ok(Ok((true, (Vec::new(), Vec::new())))),
                    "Deleted the preset 'Mine'.",
                    "info",
                ),
                (Ok(Err("disk full".to_owned())), "disk full", "error"),
                (
                    Err(Lost::Closed),
                    "The preset could not be deleted: the work was stopped before it ended.",
                    "error",
                ),
            ];
            for (answer, text, kind) in deleted {
                dismiss_test_window(&ui);
                land_deleted(None, &ui, "Mine", answer);
                assert_eq!(shown(&ui), told(text, kind));
            }
            let saved = [
                (
                    Ok(Ok((Vec::new(), Vec::new()))),
                    "Saved the preset 'Mine'.",
                    "success",
                ),
                (Ok(Err("disk full".to_owned())), "disk full", "error"),
                (
                    Err(Lost::Closed),
                    "The preset could not be saved: the work was stopped before it ended.",
                    "error",
                ),
            ];
            for (answer, text, kind) in saved {
                dismiss_test_window(&ui);
                land_saved(None, &ui, "Mine", answer);
                assert_eq!(shown(&ui), told(text, kind));
            }
            let before = shown(&ui);
            land_name_check(None, "Mine", Ok(Ok((Vec::new(), Vec::new()))));
            assert_eq!(shown(&ui), before);
        });

        let db = db();
        let pattern = solved(TemplateId::Watermelon);
        write_preset(&db, "Mine", &pattern).expect("the first write");
        let presets = write_preset(&db, "Mine", &pattern).expect("the replacing write");
        assert_eq!(presets, (vec![("Mine".to_owned(), pattern)], Vec::new()));
        assert_eq!(store::preset_lists(&db).expect("the presets"), presets);
    }

    #[test]
    fn the_answers_of_the_library_reach_the_name_field() {
        let pattern = solved(TemplateId::Uniform);
        let lists = (vec![("Mine".to_owned(), pattern.clone())], Vec::new());
        let naming = |open: bool| {
            let mut session = Session::blank(
                pattern.clone(),
                GemMaterial::diamond(),
                OwnColor::single([50.0, 30.0, 100.0]),
            );
            session.apply(PatternAction::OpenGallery, 0.0);
            session.apply(PatternAction::SavePreset, 0.0);
            if !open {
                session.apply(PatternAction::CloseGallery, 0.0);
            }
            session
        };
        let tell = |text: &str| NameStep::Tell(text.to_owned());
        let taken = "A preset called 'Mine' exists already. Press Replace to overwrite it.";

        for (open, read, name, step) in [
            (true, Ok(()), "Rim", NameStep::Store(Box::new(pattern.clone()))),
            (true, Ok(()), "Mine", NameStep::Refused),
            (true, Err("read failed"), "Rim", NameStep::Refused),
            (false, Ok(()), "Mine", tell(taken)),
            (false, Err("read failed"), "Rim", tell("read failed")),
        ] {
            let mut session = naming(open);
            let answer = read.map(|()| lists.clone()).map_err(str::to_owned);
            let refused = step == NameStep::Refused;
            assert_eq!(check_name(&mut session, answer, name, 0.0), step, "{name}");
            match read {
                Ok(()) => assert_eq!(session.saved_presets, lists.0),
                Err(text) => {
                    assert_eq!(session.saved_presets, [] as [(std::string::String, pleochroma_cut_core::material::ColorPattern); 0]);
                    if refused {
                        assert_eq!(session.core.preset_name_refusal(), Some(text));
                    }
                }
            }
        }

        for (open, write, step) in [
            (true, Ok(()), None),
            (true, Err("write failed"), Some(NameStep::Refused)),
            (false, Err("write failed"), Some(tell("write failed"))),
        ] {
            let mut session = naming(open);
            let answer = write.map(|()| lists.clone()).map_err(str::to_owned);
            assert_eq!(take_saved(&mut session, answer), step, "{open} {write:?}");
            match write {
                Ok(()) => assert_eq!(session.saved_presets, lists.0),
                Err(text) => {
                    assert_eq!(session.saved_presets, [] as [(std::string::String, pleochroma_cut_core::material::ColorPattern); 0]);
                    if open {
                        assert_eq!(session.core.preset_name_refusal(), Some(text));
                    }
                }
            }
        }
    }

    #[test]
    fn the_answer_deletes_the_preset_that_was_asked_about() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            for (name, can_delete, want) in [
                ("Mine", true, Some("Mine".to_owned())),
                ("Future", false, None),
            ] {
                with_session(&t.host, |session| {
                    session.core.set_delete_prompt(PresetDeletePrompt {
                        name: name.to_owned(),
                        sentence: format!("About {name}."),
                        can_delete,
                    });
                });
                assert_eq!(with_session(&t.host, answered_delete).flatten(), want);
                assert!(t.read(|session| session.core.delete_prompt().is_none()));
            }
            assert_eq!(with_session(&t.host, answered_delete).flatten(), None);
        });
    }

    #[test]
    fn a_save_returns_both_lists() {
        let db = db();
        db.save_color_pattern_preset(&ColorPatternPresetRow {
            name: "Old".to_owned(),
            pattern_json: "{ not json".to_owned(),
            version: 1,
        })
        .expect("the damaged row");
        let a = solved(TemplateId::Bicolor);
        let b = solved(TemplateId::Tricolor);
        store::save_preset(&db, "Twice", &a).expect("the first preset");
        let old = [("Old".to_owned(), PresetState::Damaged)];
        let old_row = || {
            db.load_color_pattern_presets()
                .expect("the rows")
                .into_iter()
                .find(|row| row.name == "Old")
                .map(|row| (row.pattern_json, row.version))
        };

        let (saved, unreadable) = write_preset(&db, "New", &a).expect("a new name");
        assert_eq!(
            saved,
            [("New".to_owned(), a.clone()), ("Twice".to_owned(), a.clone())]
        );
        assert_eq!(unreadable, old);

        let (saved, unreadable) = write_preset(&db, "twice", &b).expect("a taken name");
        assert_eq!(
            saved,
            [("New".to_owned(), a), ("Twice".to_owned(), b.clone())]
        );
        assert_eq!(unreadable, old);

        assert!(write_preset(&db, "Old", &b).is_err());
        assert_eq!(old_row(), Some(("{ not json".to_owned(), 1)));
    }

    #[test]
    fn a_preset_another_window_deleted_is_reported_as_gone() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let here = || {
                let model = t.host.window.global::<MessageModel>();
                (model.get_text().to_string(), model.get_kind().to_string())
            };
            let has_x = || {
                t.model()
                    .get_preset_tiles()
                    .iter()
                    .any(|tile| tile.key.as_str() == "X")
            };
            let pattern = solved(TemplateId::Bicolor);
            let lists = || {
                (
                    vec![("Keep".to_owned(), pattern.clone())],
                    vec![("Old".to_owned(), PresetState::Damaged)],
                )
            };
            let session_lists = || {
                t.read(|session| {
                    (
                        session.saved_presets.clone(),
                        session.unreadable_presets.clone(),
                    )
                })
            };
            for (deleted, text) in [
                (true, "Deleted the preset 'X'."),
                (false, "The preset 'X' was already gone."),
            ] {
                with_session(&t.host, |session| {
                    session.saved_presets = vec![("X".to_owned(), pattern.clone())];
                });
                gallery::push(&t.host);
                assert!(has_x());
                land_deleted(Some(&t.host), t.main(), "X", Ok(Ok((deleted, lists()))));
                assert_eq!(here(), told(text, "info"));
                assert_eq!(session_lists(), lists());
                assert!(!has_x());
            }

            let failures = [
                (Ok(Err("locked".to_owned())), "locked"),
                (
                    Err(Lost::Panicked),
                    "The preset could not be deleted: the work stopped because of an internal \
                     error.",
                ),
            ];
            for (answer, text) in failures {
                land_deleted(Some(&t.host), t.main(), "X", answer);
                assert_eq!(here(), told(text, "error"));
                assert_eq!(session_lists(), lists());
            }

            dismiss_test_window(t.main());
            land_deleted(None, t.main(), "X", Ok(Ok((false, lists()))));
            assert_eq!(
                shown(t.main()),
                told("The preset 'X' was already gone.", "info")
            );
        });
    }
}
