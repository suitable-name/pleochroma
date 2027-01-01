//! "Paste pairing link" of the Remote Coordinator dialog, and finding a moved coordinator again.
//!
//! Confirming the parsed link redeems its code and stages a complete certificate bundle.
//! Save checks the folder on a worker and commits the new endpoint. Closing the dialog drops
//! the offer and any staged attempt. A code that was not used can be tried again; a used one
//! asks for a new link.
//!
//! [`install_rediscovery`] gives `bridge::remote::rediscover` the function that runs when no
//! saved address answers: it searches the local network for the coordinator of the saved
//! certificate authority, checks it with a real handshake using the saved certificates, and
//! only then saves the address it moved to.

use super::worker_callbacks::{RemoteChanges, SaveStep, save_step, settings_dir};
use crate::{
    MainWindow, RemoteWorkerModel,
    bridge::remote::{
        enroll::FolderUse,
        pair::{self, PairFailure, PairOffer, Paired},
        rediscover,
        remote_render::verify_announced,
    },
    gui::{
        background::{Lost, run_in_background},
        messages::MessageKind,
        show_toast,
    },
    settings::{RemoteEndpoint, persist::SettingsWriteError},
};
use pleochroma_net::discovery::Found;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError};

const STAGE_PASTE: i32 = 0;
const STAGE_CONFIRM: i32 = 1;
const STAGE_PAIRING: i32 = 2;
const STAGE_SAVE: i32 = 3;

#[derive(Default)]
struct PairingState {
    request: u64,
    offer: Option<(u64, PairOffer)>,
    staged: Option<(u64, Paired)>,
}

pub(super) fn setup_pairing_callbacks(ui: &MainWindow, changes: &Arc<RemoteChanges>) {
    let pending = Arc::new(Mutex::new(PairingState::default()));
    setup_read_link_callback(ui, changes, &pending);
    setup_confirm_callback(ui, changes, &pending);
    setup_cancel_callback(ui, changes, &pending);
}

fn setup_read_link_callback(
    ui: &MainWindow,
    changes: &Arc<RemoteChanges>,
    pending: &Arc<Mutex<PairingState>>,
) {
    let changes = Arc::clone(changes);
    let pending = Arc::clone(pending);
    let weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_read_pairing_link(move |text| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let model = ui.global::<RemoteWorkerModel>();
            if model.get_saving_remote() {
                return;
            }
            reset_pairing(&ui, &pending);
            match pair::read_pairing_link(text.as_str()) {
                Ok(offer) => {
                    let (revision, saved) = changes.settings.remote_snapshot();
                    let replaces = saved.as_ref().map_or_default(RemoteEndpoint::display_name);
                    model.set_pair_name(offer.shown_name().into());
                    model.set_pair_address_summary(offer.address_summary().into());
                    model.set_pair_replaces(replaces.into());
                    pending.lock().unwrap_or_else(PoisonError::into_inner).offer =
                        Some((revision, offer));
                    model.set_pair_stage(STAGE_CONFIRM);
                }
                Err(words) => model.set_pair_error(words.into()),
            }
        });
}

fn setup_confirm_callback(
    ui: &MainWindow,
    changes: &Arc<RemoteChanges>,
    pending: &Arc<Mutex<PairingState>>,
) {
    let changes = Arc::clone(changes);
    let pending = Arc::clone(pending);
    let weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_confirm_pairing(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let model = ui.global::<RemoteWorkerModel>();
            if model.get_saving_remote() {
                return;
            }
            match model.get_pair_stage() {
                STAGE_CONFIRM => stage_pairing(&ui, &changes, &pending),
                STAGE_SAVE => save_pairing(&ui, &changes, &pending),
                _ => {}
            }
        });
}

/// Forgets the link, a pairing that runs and staged certificates, and shows the paste field.
fn reset_pairing(ui: &MainWindow, pending: &Mutex<PairingState>) {
    let retired = {
        let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
        state.request += 1;
        (state.offer.take(), state.staged.take())
    };
    drop(retired);
    let model = ui.global::<RemoteWorkerModel>();
    model.set_pair_error("".into());
    model.set_pair_stage(STAGE_PASTE);
}

fn setup_cancel_callback(
    ui: &MainWindow,
    changes: &Arc<RemoteChanges>,
    pending: &Arc<Mutex<PairingState>>,
) {
    let changes = Arc::clone(changes);
    let pending = Arc::clone(pending);
    let weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>().on_cancel_pairing(move || {
        if let Some(ui) = weak.upgrade() {
            reset_pairing(&ui, &pending);
            changes.abandon_form(&ui);
        }
    });
}

fn stage_pairing(
    ui: &MainWindow,
    changes: &Arc<RemoteChanges>,
    pending: &Arc<Mutex<PairingState>>,
) {
    let (request, revision, offer) = {
        let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((revision, offer)) = state.offer.take() else {
            return;
        };
        (state.request, revision, offer)
    };
    let model = ui.global::<RemoteWorkerModel>();
    if revision != changes.settings.remote_revision() {
        model.set_pair_stage(STAGE_PASTE);
        model.set_pair_error(
            "The coordinator changed since you reviewed the link. Review it again.".into(),
        );
        return;
    }
    model.set_pair_error("".into());
    model.set_pair_stage(STAGE_PAIRING);
    let pending = Arc::clone(pending);
    let changes = Arc::clone(changes);
    run_in_background(
        "worker-pairing",
        ui,
        move || {
            let result = pair::pair(&offer, &settings_dir());
            (offer, result)
        },
        move |ui, answer| finish_staging(ui, &changes, &pending, (request, revision), answer),
    );
}

/// What the dialog does with the answer of the pairing job.
#[derive(Debug, PartialEq)]
enum PairLanding<T, K> {
    /// Nobody waits for it.
    Dropped,
    /// The coordinator was changed meanwhile.
    Changed,
    Save(T),
    /// The code was not used: the offer goes back.
    Again(K, String),
    Paste(String),
}

fn pair_landing<T, K>(
    wanted: bool,
    unchanged: bool,
    answer: Result<(K, Result<T, PairFailure>), Lost>,
) -> PairLanding<T, K> {
    if !wanted {
        return PairLanding::Dropped;
    }
    if !unchanged {
        return PairLanding::Changed;
    }
    match answer {
        Ok((_, Ok(paired))) => PairLanding::Save(paired),
        Ok((offer, Err(PairFailure::TryAgain(words)))) => PairLanding::Again(offer, words),
        Ok((_, Err(PairFailure::NewLink(words)))) => PairLanding::Paste(words),
        Err(lost) => PairLanding::Paste(lost.sentence("The pairing could not be finished")),
    }
}

/// What an answer of the pairing thread meets on the window thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Landing {
    /// A newer try, a cancel or a closed form raised the number: that one owns the stage.
    Old,
    /// Nobody waits: the panel is closed.
    Closed,
    Wanted,
}

/// Why the answer of request number `request` is wanted or not.
const fn landing(request: u64, current: u64, dialog_open: bool) -> Landing {
    if request != current {
        Landing::Old
    } else if dialog_open {
        Landing::Wanted
    } else {
        Landing::Closed
    }
}

/// Told when a pairing ends after its panel is gone: the link behind it is used up.
const LINK_SPENT: &str = "The pairing finished after you closed the panel and was dropped. A link \
                          works once: copy a new one from the other computer to try again.";

fn finish_staging(
    ui: &MainWindow,
    changes: &RemoteChanges,
    pending: &Mutex<PairingState>,
    (request, revision): (u64, u64),
    answer: Result<(PairOffer, Result<Paired, PairFailure>), Lost>,
) {
    let model = ui.global::<RemoteWorkerModel>();
    let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
    let met = landing(request, state.request, model.get_dialog_open());
    let unchanged = changes.settings.remote_revision() == revision;
    let spent = met != Landing::Wanted && matches!(answer, Ok((_, Ok(_))));
    match pair_landing(met == Landing::Wanted, unchanged, answer) {
        PairLanding::Dropped => {
            drop(state); // `reset_pairing` takes the same lock
            if met == Landing::Closed {
                reset_pairing(ui, pending);
            }
            if spent {
                show_toast(ui, LINK_SPENT, MessageKind::Warning);
            }
        }
        PairLanding::Changed => {
            model.set_pair_stage(STAGE_PASTE);
            model.set_pair_error(
                "The coordinator changed during pairing. Use a new pairing link.".into(),
            );
        }
        PairLanding::Save(paired) => {
            state.staged = Some((revision, paired));
            drop(state);
            model.set_pair_stage(STAGE_SAVE);
        }
        PairLanding::Again(offer, words) => {
            state.offer = Some((revision, offer));
            drop(state);
            model.set_pair_error(words.into());
            model.set_pair_stage(STAGE_CONFIRM);
        }
        PairLanding::Paste(words) => {
            drop(state);
            model.set_pair_error(words.into());
            model.set_pair_stage(STAGE_PASTE);
        }
    }
}

/// A staged pairing on its way through the folder check.
struct PairingSave {
    request: u64,
    revision: u64,
    previous: Option<RemoteEndpoint>,
    paired: Paired,
}

fn save_pairing(
    ui: &MainWindow,
    changes: &Arc<RemoteChanges>,
    pending: &Arc<Mutex<PairingState>>,
) {
    let (request, revision, paired) = {
        let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((revision, paired)) = state.staged.take() else {
            return;
        };
        (state.request, revision, paired)
    };
    let model = ui.global::<RemoteWorkerModel>();
    let (current_revision, previous) = changes.settings.remote_snapshot();
    if current_revision != revision {
        model.set_pair_stage(STAGE_PASTE);
        model.set_pair_error(
            "The coordinator changed during pairing. Use a new pairing link.".into(),
        );
        return;
    }
    let path = paired.bundle.path().to_path_buf();
    let save = PairingSave {
        request,
        revision,
        previous,
        paired,
    };
    let changes = Arc::clone(changes);
    let pending = Arc::clone(pending);
    RemoteChanges::check_folder(ui, path.clone(), Some(path), move |ui, answer| {
        finish_pairing_save(ui, &changes, &pending, save, answer);
    });
}

/// Commits a staged pairing after the folder check, or puts it back.
fn finish_pairing_save(
    ui: &MainWindow,
    changes: &RemoteChanges,
    pending: &Arc<Mutex<PairingState>>,
    save: PairingSave,
    answer: Result<Result<FolderUse, String>, Lost>,
) {
    let PairingSave {
        request,
        revision,
        previous,
        paired,
    } = save;
    let model = ui.global::<RemoteWorkerModel>();
    match save_step(answer, true) {
        SaveStep::Submit { .. } => {}
        SaveStep::PutBack(words) => {
            let mut state = pending.lock().unwrap_or_else(PoisonError::into_inner);
            if state.request == request {
                state.staged = Some((revision, paired));
                drop(state);
                model.set_pair_stage(STAGE_SAVE);
                model.set_pair_error(words.into());
            }
            return;
        }
        SaveStep::Refuse(words) => {
            if pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .request
                == request
            {
                model.set_pair_stage(STAGE_PASTE);
                model.set_pair_error(words.into());
            }
            return;
        }
    }
    let endpoint = previous.unwrap_or_default().paired(
        &paired.name,
        paired.addresses,
        paired.enroll_port,
        paired.bundle.path().to_string_lossy().as_ref(),
    );
    let name = endpoint.display_name();
    let settings = Arc::clone(&changes.settings);
    let pending = Arc::clone(pending);
    changes.submit(
        ui,
        revision,
        Some(endpoint),
        Some(paired.bundle),
        move |ui, error| {
            if pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .request
                != request
            {
                return;
            }
            let model = ui.global::<RemoteWorkerModel>();
            model.set_pair_stage(STAGE_PASTE);
            if let Some(message) = error {
                let message = format!("Could not save the coordinator. {message}");
                model.set_pair_error(message.clone().into());
                show_toast(ui, &message, MessageKind::Error);
            } else {
                show_toast(ui, &format!("Paired with {name}."), MessageKind::Success);
                super::use_remote::ask_if_unused(ui, &settings.snapshot().settings, &name);
            }
        },
    );
}

/// What the window does with the answer to a new address that was saved by itself.
#[derive(Debug, PartialEq, Eq)]
enum Moved {
    /// Saved, under this revision.
    Told(u64),
    /// The file holds another coordinator, which this window uses now.
    TakenOver,
    NotSaved,
}

const fn moved_answer(answer: &Result<u64, SettingsWriteError>) -> Moved {
    match answer {
        Ok(revision) => Moved::Told(*revision),
        Err(SettingsWriteError::Conflict) => Moved::TakenOver,
        Err(_) => Moved::NotSaved,
    }
}

const TAKEN_OVER_TEXT: &str = "Another window of Pleochroma Cut has stored another remote \
                               coordinator. This window uses it now.";

/// Installs what runs when no saved address of a link-paired coordinator answers: search the
/// local network for it ([`rediscover::find`], matched by the saved certificate authority and
/// proven by a handshake with the saved certificates), save the address list it announces, the
/// answering address first, and say so in plain words, for example "Studio PC moved to
/// 192.168.1.40". A coordinator that answers at a saved address has not moved. A fake
/// announcement fails the handshake and never changes the saved settings.
pub(super) fn install_rediscovery(ui: &MainWindow, changes: &Arc<RemoteChanges>) {
    let changes = Arc::downgrade(changes);
    // `slint::Weak` is only `Send`; the mutex makes the handler `Sync`.
    let ui_weak = Mutex::new(ui.as_weak());
    rediscover::set_handler(move |cert_dir: &str| {
        let Some(changes) = changes.upgrade() else {
            return;
        };
        let (revision, saved) = changes.settings.remote_snapshot();
        let Some(saved) = saved
            .filter(|endpoint| endpoint.fixed_name && endpoint.connection.cert_dir == cert_dir)
        else {
            return;
        };
        // An announcement is only a claim: anyone on the network can copy the public
        // certificate authority tag. Only a coordinator that completes the handshake with the
        // saved certificates (fixed-name verification) is accepted, and until then nothing is
        // saved. A failed candidate does not end the search.
        let worker = saved.connection.clone();
        let saved_addresses = saved.endpoint_addresses();
        let verify = |found: &Found| {
            let candidates = rediscover::candidates_for(found, &saved_addresses);
            let answers = verify_announced(&worker, &candidates).ok()?;
            rediscover::best_answer(&answers, &saved_addresses)
        };
        let Ok(located) = rediscover::find(cert_dir, rediscover::SEARCH_TIME, verify) else {
            return;
        };
        let Some(addresses) = rediscover::moved_addresses(&located, &saved_addresses) else {
            return;
        };
        let status = rediscover::moved_status(&saved.connection.name, &addresses);
        let moved = saved.moved_to(addresses);
        let ui_weak = ui_weak
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // This window changed its coordinator itself meanwhile: the found address is of no use.
        if changes.settings.remote_revision() != revision {
            return;
        }
        let changes_for_result = Arc::clone(&changes);
        changes
            .settings
            .commit_remote(revision, Some(moved), move |result| match moved_answer(&result) {
                Moved::Told(saved_revision) => {
                    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                        if changes_for_result.settings.remote_revision() != saved_revision {
                            return;
                        }
                        changes_for_result.refresh(&ui);
                        ui.global::<RemoteWorkerModel>()
                            .set_rediscovery_status(status.clone().into());
                        show_toast(&ui, &status, MessageKind::Info);
                    });
                }
                Moved::TakenOver => {
                    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                        changes_for_result.refresh(&ui);
                        show_toast(&ui, TAKEN_OVER_TEXT, MessageKind::Warning);
                    });
                }
                Moved::NotSaved => {
                    if let Err(error) = result {
                        tracing::warn!("Could not save the coordinator's new address: {error}");
                    }
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MessageModel, bridge::remote::enroll::fixture::staged_fixture, settings::SettingsPersister,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
    use std::path::Path;

    fn offer() -> PairOffer {
        let text = PairingLink::new(
            PeerRole::Viewer,
            "Studio PC",
            vec!["192.168.1.20:7878".parse().unwrap()],
            7879,
            "GW1-AbCdEf-0123456789",
        )
        .build()
        .unwrap();
        pair::read_pairing_link(&text).unwrap()
    }

    fn paired(folder: &Path) -> Paired {
        Paired {
            name: "Studio PC".to_owned(),
            addresses: vec!["192.168.1.20:7878".to_owned()],
            enroll_port: 7879,
            bundle: staged_fixture(folder),
        }
    }

    #[test]
    fn an_answer_meets_a_newer_try_a_closed_panel_or_its_waiter() {
        for (request, current, dialog_open, expected) in [
            (1, 1, true, Landing::Wanted),
            (1, 1, false, Landing::Closed),
            (1, 2, true, Landing::Old),
            (1, 2, false, Landing::Old),
        ] {
            assert_eq!(
                landing(request, current, dialog_open),
                expected,
                "{request} {current} {dialog_open}"
            );
        }
    }

    /// One late answer and what it leaves behind.
    struct LateAnswer {
        open: bool,
        stage: i32,
        request: u64,
        changed: u64,
        refused: bool,
        left: (i32, &'static str, bool, bool),
        current: u64,
    }

    const LATE_ANSWERS: [LateAnswer; 5] = [
        LateAnswer {
            open: true,
            stage: STAGE_CONFIRM,
            request: 0,
            changed: 0,
            refused: false,
            left: (STAGE_CONFIRM, "", false, false),
            current: 1,
        },
        LateAnswer {
            open: false,
            stage: STAGE_PAIRING,
            request: 1,
            changed: 0,
            refused: false,
            left: (STAGE_PASTE, "", false, false),
            current: 2,
        },
        LateAnswer {
            open: true,
            stage: STAGE_PAIRING,
            request: 1,
            changed: 1,
            refused: false,
            left: (
                STAGE_PASTE,
                "The coordinator changed during pairing. Use a new pairing link.",
                false,
                false,
            ),
            current: 1,
        },
        LateAnswer {
            open: true,
            stage: STAGE_PAIRING,
            request: 1,
            changed: 0,
            refused: false,
            left: (STAGE_SAVE, "", true, false),
            current: 1,
        },
        LateAnswer {
            open: true,
            stage: STAGE_PAIRING,
            request: 1,
            changed: 0,
            refused: true,
            left: (STAGE_CONFIRM, "refused", false, true),
            current: 1,
        },
    ];

    #[test]
    fn a_late_pairing_answer_leaves_the_right_stage() {
        on_ui_thread(|| {
            for (row, late) in LATE_ANSWERS.iter().enumerate() {
                let folder = tempfile::tempdir().expect("a folder");
                let ui = MainWindow::new().expect("a window");
                let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                    .expect("a store");
                let store = Arc::new(store);
                let changes = RemoteChanges::for_test(&ui, &store, folder.path());
                let model = ui.global::<RemoteWorkerModel>();
                if late.open {
                    model.invoke_open_dialog();
                }
                model.set_pair_stage(late.stage);
                let pending = Mutex::new(PairingState {
                    request: 1,
                    ..PairingState::default()
                });
                let revision = store.remote_revision() + late.changed;
                let result = if late.refused {
                    Err(PairFailure::TryAgain("refused".into()))
                } else {
                    Ok(paired(folder.path()))
                };
                finish_staging(
                    &ui,
                    &changes,
                    &pending,
                    (late.request, revision),
                    Ok((offer(), result)),
                );
                let state = pending.try_lock().expect("the lock is free");
                let error = model.get_pair_error();
                let left = (
                    model.get_pair_stage(),
                    error.as_str(),
                    state.staged.is_some(),
                    state.offer.is_some(),
                );
                assert_eq!(left, late.left, "row {row}");
                assert_eq!(state.request, late.current, "row {row}");
            }
        });
    }

    /// How the pairing job of a row ends.
    #[derive(Clone, Copy)]
    enum Ending {
        Paired,
        Refused,
        Lost,
    }

    #[test]
    fn a_pairing_that_ends_after_the_panel_closed_is_told() {
        on_ui_thread(|| {
            // Panel open, stage before, request of the answer, ending, told, stage after.
            let rows = [
                (true, STAGE_CONFIRM, 0, Ending::Paired, true, STAGE_CONFIRM),
                (true, STAGE_CONFIRM, 0, Ending::Refused, false, STAGE_CONFIRM),
                (true, STAGE_CONFIRM, 0, Ending::Lost, false, STAGE_CONFIRM),
                (false, STAGE_PAIRING, 1, Ending::Paired, true, STAGE_PASTE),
            ];
            for (row, (open, stage, request, ending, told, left)) in rows.into_iter().enumerate() {
                let folder = tempfile::tempdir().expect("a folder");
                let ui = MainWindow::new().expect("a window");
                let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                    .expect("a store");
                let store = Arc::new(store);
                let changes = RemoteChanges::for_test(&ui, &store, folder.path());
                let model = ui.global::<RemoteWorkerModel>();
                if open {
                    model.invoke_open_dialog();
                }
                model.set_pair_stage(stage);
                let pending = Mutex::new(PairingState {
                    request: 1,
                    ..PairingState::default()
                });
                let mut path = None;
                let answer = match ending {
                    Ending::Paired => {
                        let paired = paired(folder.path());
                        path = Some(paired.bundle.path().to_path_buf());
                        Ok((offer(), Ok(paired)))
                    }
                    Ending::Refused => {
                        Ok((offer(), Err(PairFailure::TryAgain("refused".into()))))
                    }
                    Ending::Lost => Err(Lost::Panicked),
                };
                let revision = store.remote_revision();
                finish_staging(&ui, &changes, &pending, (request, revision), answer);

                let message = ui.global::<MessageModel>();
                if told {
                    assert_eq!(message.get_text(), LINK_SPENT, "row {row}");
                    assert_eq!(message.get_kind(), "warning", "row {row}");
                } else {
                    assert_eq!(message.get_text(), "", "row {row}");
                }
                assert_eq!(model.get_pair_stage(), left, "row {row}");
                if let Some(path) = path {
                    assert!(!path.exists(), "row {row}");
                }
                assert!(
                    pending.try_lock().expect("the lock is free").staged.is_none(),
                    "row {row}"
                );
            }
        });
    }

    #[test]
    fn a_moved_coordinator_that_was_replaced_is_told() {
        let refused = SettingsWriteError::Conflict;
        assert_eq!(moved_answer(&Ok(4)), Moved::Told(4));
        assert_eq!(moved_answer(&Err(refused)), Moved::TakenOver);
        assert_eq!(
            moved_answer(&Err(SettingsWriteError::RecoveryRequired)),
            Moved::NotSaved
        );
        assert_eq!(
            moved_answer(&Err(SettingsWriteError::WriterDisconnected)),
            Moved::NotSaved
        );
    }

    #[test]
    fn a_spent_code_returns_to_the_paste_step() {
        let failed = |failure: PairFailure| Ok(('k', Err::<u8, _>(failure)));
        let land = |wanted, unchanged, answer| pair_landing::<u8, char>(wanted, unchanged, answer);
        let again = PairFailure::TryAgain("no route".into());
        assert_eq!(
            land(true, true, failed(again)),
            PairLanding::Again('k', "no route".into())
        );
        let used = || failed(PairFailure::NewLink("used up".into()));
        assert_eq!(
            land(true, true, used()),
            PairLanding::Paste("used up".into())
        );
        assert_eq!(land(false, true, used()), PairLanding::Dropped);
        assert_eq!(land(false, true, Ok(('k', Ok(1)))), PairLanding::Dropped);
        assert_eq!(land(true, false, Ok(('k', Ok(1)))), PairLanding::Changed);
        assert_eq!(land(true, false, used()), PairLanding::Changed);
        assert_eq!(land(true, true, Ok(('k', Ok(1)))), PairLanding::Save(1));
        assert_eq!(land(false, true, Err(Lost::Closed)), PairLanding::Dropped);
        assert_eq!(
            land(true, true, Err(Lost::Panicked)),
            PairLanding::Paste(
                "The pairing could not be finished: the work stopped because of an internal \
                 error."
                    .into()
            )
        );
    }
}
