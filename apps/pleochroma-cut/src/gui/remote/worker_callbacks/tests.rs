//! Tests of the callbacks of the Remote Coordinator dialog.

use super::*;

#[test]
fn a_token_redemption_answer_distinguishes_a_change_from_a_loss() {
    assert_eq!(
        claim_result(false, Ok(Ok(1))),
        Err("The coordinator changed during enrollment. Redeem a new token.".to_owned())
    );
    assert_eq!(claim_result(true, Ok(Ok(1))), Ok(1));
    assert_eq!(claim_result::<u8>(true, Ok(Err("bad token".into()))), Err("bad token".into()));
    assert_eq!(
        claim_result::<u8>(true, Err(Lost::NotStarted("no".into()))),
        Err("The token could not be redeemed: the worker thread could not be created (no).".into())
    );
}
use crate::{
    MessageModel,
    bridge::remote::enroll::fixture::staged_fixture,
    gui::remote::{refresh_remote_ui, worker_settings::to_worker_item},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_net::{
    client::PeerServices,
    messages::{Backend, PayloadEncoding, RenderCapability},
};

/// The sentence of a refused staged bundle.
const CHANGED: &str = "The coordinator changed during enrollment. Redeem a new token.";

fn capability(backend: Backend) -> RenderCapability {
    RenderCapability {
        backend,
        max_pixels: 1,
        min_cadence_ms: 100,
        hdr: false,
    }
}

fn info(source_hashes_differ: bool) -> ConnectionInfo {
    ConnectionInfo {
        protocol_version: 47,
        build_hash: [0; 8],
        render: Some(capability(Backend::Cpu { threads: 8 })),
        services: PeerServices {
            library: false,
            tilt_curves: false,
            zoning: false,
        },
        payload_encoding: PayloadEncoding::Raw,
        source_hashes_differ,
    }
}

fn paired() -> RemoteEndpoint {
    RemoteEndpoint::default().paired(
        "Studio PC",
        vec!["192.168.1.20:7878".to_string(), "10.0.0.5:7878".to_string()],
        7879,
        "C:/certs/studio-pc",
    )
}

fn moved() -> RemoteEndpoint {
    paired().moved_to(vec!["192.168.1.40:7878".to_string()])
}

/// `paired` under another name and with another folder: not the same coordinator.
fn another() -> RemoteEndpoint {
    let mut other = paired();
    other.connection.name = "Other".to_string();
    other.connection.cert_dir = "x".to_string();
    other
}

fn window_and_store(folder: &Path) -> (MainWindow, Arc<SettingsPersister>) {
    let ui = MainWindow::new().expect("a window");
    let (store, _) = SettingsPersister::load(folder.join("settings.toml")).expect("a store");
    (ui, Arc::new(store))
}

/// Saves `endpoint` and waits for the writer's answer.
fn saved(settings: &SettingsPersister, endpoint: Option<RemoteEndpoint>) {
    let (tx, rx) = std::sync::mpsc::channel();
    settings.commit_remote(settings.remote_revision(), endpoint, move |result| {
        tx.send(result).expect("the test waits");
    });
    rx.recv().expect("an answer").expect("saved");
}

#[test]
fn the_answer_of_the_folder_check_decides_the_save() {
    assert_eq!(
        save_step(Err(Lost::Closed), true),
        SaveStep::PutBack(
            "The coordinator could not be saved: the work was stopped before it ended.".to_owned()
        )
    );
    assert_eq!(
        save_step(Ok(Err("Incomplete.".into())), true),
        SaveStep::Refuse("Incomplete.".to_owned())
    );
    assert_eq!(
        save_step(Ok(Ok(FolderUse::Staged)), true),
        SaveStep::Submit { with_bundle: true }
    );
    assert_eq!(
        save_step(Ok(Ok(FolderUse::Staged)), false),
        SaveStep::Refuse(CHANGED.to_owned())
    );
    for unchanged in [true, false] {
        assert_eq!(
            save_step(Ok(Ok(FolderUse::Other)), unchanged),
            SaveStep::Submit { with_bundle: false }
        );
    }
}

#[test]
fn served_by_names_a_coordinator_by_its_worker_count() {
    for (threads, words) in [
        (0, "CPU, 0 threads"),
        (1, "CPU, 1 thread"),
        (2, "CPU, 2 threads"),
        (8, "CPU, 8 threads"),
    ] {
        let cpu = capability(Backend::Cpu { threads });
        assert_eq!(backend_label(Some(&cpu)), words);
    }
    for (workers, words) in [
        (0, "coordinator (0 workers)"),
        (1, "coordinator (1 worker)"),
        (3, "coordinator (3 workers)"),
    ] {
        let coordinator = capability(Backend::Coordinator {
            workers,
            threads: 0,
            gpus: 0,
        });
        assert_eq!(backend_label(Some(&coordinator)), words);
    }
    assert_eq!(backend_label(None), "library only (no render capacity)");
}

#[test]
fn the_verdict_names_the_backend_the_failure_or_the_loss() {
    let compatible = "Compatible: CPU, 8 threads (protocol v47)";
    assert_eq!(
        test_verdict(Ok(Ok(info(false)))),
        (compatible.to_owned(), false)
    );
    assert_eq!(
        test_verdict(Ok(Ok(info(true)))),
        (
            format!("{compatible}. Same version, but built from other source code."),
            false
        )
    );
    let coordinator = ConnectionInfo {
        render: Some(capability(Backend::Coordinator {
            workers: 3,
            threads: 16,
            gpus: 1,
        })),
        ..info(false)
    };
    assert_eq!(
        test_verdict(Ok(Ok(coordinator))),
        (
            "Compatible: coordinator (3 workers) (protocol v47)".to_owned(),
            false
        )
    );
    assert_eq!(
        test_verdict(Ok(Err("No route".into()))),
        ("No route".to_owned(), true)
    );
    assert_eq!(
        test_verdict(Err(Lost::Panicked)),
        (
            "The connection could not be tested: the work stopped because of an internal error."
                .to_owned(),
            true
        )
    );
}

#[test]
fn a_late_answer_writes_nothing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let model = ui.global::<RemoteWorkerModel>();
        let running = ConnectionTest {
            address: "b".into(),
            cert_dir: "cb".into(),
            running: true,
            ..ConnectionTest::default()
        };
        model.set_connection_test(running.clone());
        land_connection_test(
            &ui,
            ("a".into(), "ca".into()),
            false,
            Ok(Err("late".into())),
        );
        assert_eq!(model.get_connection_test(), running);
        land_connection_test(
            &ui,
            ("b".into(), "cb".into()),
            true,
            Ok(Err("No route".into())),
        );
        assert_eq!(
            model.get_connection_test(),
            ConnectionTest {
                address: "b".into(),
                cert_dir: "cb".into(),
                running: false,
                is_error: true,
                text: "No route".into(),
            }
        );
        refresh_remote_ui(&ui, None);
        assert_eq!(model.get_connection_test(), ConnectionTest::default());
    });
}

#[test]
fn rust_remembers_what_the_form_was_filled_with() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, store) = window_and_store(folder.path());
        let changes = RemoteChanges::for_test(&ui, &store, folder.path());
        setup_form_opened_callback(&ui, &changes);
        let model = ui.global::<RemoteWorkerModel>();
        let mut item = to_worker_item(&RemoteEndpoint::default());
        item.name = "Studio PC".into();
        item.cadence_ms = 750;
        model.set_endpoint(item.clone());
        model.invoke_form_opened();
        let remembered = || {
            let form = changes.form.lock().unwrap();
            (form.filled.clone(), form.request)
        };
        let (filled, request) = remembered();
        assert_eq!(filled, item);
        changes.abandon_form(&ui);
        assert_eq!(remembered(), (item, request + 1));
    });
}

/// Removing the coordinator takes Remote Only back to the default, in the window, the settings
/// and the render context; another choice stays.
#[test]
fn removing_the_coordinator_leaves_remote_only() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let ui = MainWindow::new().expect("a window");
        let settings = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            crate::settings::SettingsFile::default(),
        ));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup_live_compute_target_callback(&ui, &ctx, &settings);
        let model = ui.global::<SettingsModel>();
        for (stored, index, expected) in [
            (LiveComputeTarget::RemoteOnly, 2, LiveComputeTarget::Both),
            (LiveComputeTarget::LocalOnly, 0, LiveComputeTarget::LocalOnly),
            (LiveComputeTarget::Both, 2, LiveComputeTarget::Both),
        ] {
            model.set_live_compute_target_index(live_compute_target_index(stored));
            settings.update(|s| s.settings.live_compute_target = stored);
            RenderContext::lock(&ctx).live_compute_target = stored;
            leave_remote_only(&ui, &settings);
            assert_eq!(model.get_live_compute_target_index(), index, "{stored:?}");
            assert_eq!(
                settings.snapshot().settings.live_compute_target,
                expected,
                "{stored:?}"
            );
            assert_eq!(
                RenderContext::lock(&ctx).live_compute_target,
                expected,
                "{stored:?}"
            );
        }
    });
}

/// What a row of the landing test redeemed before Save.
#[derive(Clone, Copy)]
enum Redeemed {
    Nothing,
    ForThisCoordinator,
    ForAnother,
}

#[test]
fn a_save_lands_on_what_is_saved_then() {
    on_ui_thread(|| {
        let rows = [
            (Redeemed::Nothing, FolderUse::Other),
            (Redeemed::ForThisCoordinator, FolderUse::Staged),
            (Redeemed::ForAnother, FolderUse::Staged),
            (Redeemed::ForThisCoordinator, FolderUse::Other),
        ];
        for (row, (redeemed, answer)) in rows.into_iter().enumerate() {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, store) = window_and_store(folder.path());
            let changes = RemoteChanges::for_test(&ui, &store, folder.path());
            saved(&store, Some(paired()));
            let filled = to_worker_item(&paired());
            let mut item = filled.clone();
            item.cadence_ms = 900;
            saved(&store, Some(moved()));
            let staged = match redeemed {
                Redeemed::Nothing => None,
                Redeemed::ForThisCoordinator => {
                    Some((Some(paired()), staged_fixture(folder.path())))
                }
                Redeemed::ForAnother => Some((Some(another()), staged_fixture(folder.path()))),
            };
            let bundle = staged
                .as_ref()
                .map(|(_, bundle)| bundle.path().to_path_buf());
            let request = changes.form.lock().unwrap().request;
            let save = SaveRequest {
                item,
                filled,
                request,
                staged,
            };
            land_save(&ui, &changes, save, Ok(Ok(answer)));
            store.flush();
            let now = store.remote_snapshot().1.expect("a coordinator");
            let mut cadence_only = moved();
            cadence_only.connection.cadence_ms = 900;
            match (redeemed, answer) {
                (Redeemed::ForThisCoordinator, FolderUse::Staged) => {
                    let bundle = bundle.expect("a bundle");
                    assert_eq!(now.connection.address, "192.168.1.40:7878", "row {row}");
                    assert_eq!(now.connection.cadence_ms, 900, "row {row}");
                    assert_eq!(Path::new(&now.connection.cert_dir), bundle, "row {row}");
                    assert!(bundle.exists(), "row {row}");
                }
                (Redeemed::ForAnother, _) => {
                    assert_eq!(now, moved(), "row {row}");
                    let message = ui.global::<MessageModel>();
                    assert_eq!(message.get_text(), CHANGED, "row {row}");
                    assert_eq!(message.get_kind(), "error", "row {row}");
                    assert!(!bundle.expect("a bundle").exists(), "row {row}");
                }
                _ => {
                    assert_eq!(now, cadence_only, "row {row}");
                    if let Some(bundle) = bundle {
                        assert!(!bundle.exists(), "row {row}");
                    }
                }
            }
        }
    });
}

/// A cancelled folder dialog leaves nothing to take; a picked folder is handed to the form.
#[test]
fn a_cancelled_folder_dialog_leaves_the_field_alone() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        setup_cert_dir_picker_callback(&ui);
        let model = ui.global::<RemoteWorkerModel>();
        model.set_picked_cert_dir("C:/old".into());

        crate::gui::pickers::set_test_pick_answer(None);
        model.invoke_pick_cert_dir("C:/typed".into());
        assert_eq!(model.get_picked_cert_dir(), "");

        crate::gui::pickers::set_test_pick_answer(Some("C:/new".into()));
        model.invoke_pick_cert_dir("C:/typed".into());
        assert_eq!(model.get_picked_cert_dir(), "C:/new");
    });
}

#[test]
fn a_result_is_abandoned_when_its_request_is_old_or_the_panel_is_closed() {
    assert!(!abandoned(1, 1, true));
    assert!(abandoned(1, 2, true));
    assert!(abandoned(1, 1, false));
    assert!(abandoned(1, 2, false));
}

/// What happened to the form before the answer of its token arrived.
#[derive(Clone, Copy)]
enum Before {
    Abandoned,
    Closed,
    Nothing,
}

/// How the claim of a row ends.
#[derive(Clone, Copy)]
enum Claim {
    Bundle,
    Refused,
    Lost,
}

#[test]
fn a_token_redeemed_for_a_closed_form_is_told() {
    on_ui_thread(|| {
        let rows = [
            (Before::Abandoned, Claim::Bundle),
            (Before::Closed, Claim::Bundle),
            (Before::Abandoned, Claim::Refused),
            (Before::Abandoned, Claim::Lost),
            (Before::Nothing, Claim::Bundle),
        ];
        for (row, (before, claim)) in rows.into_iter().enumerate() {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, store) = window_and_store(folder.path());
            let changes = RemoteChanges::for_test(&ui, &store, folder.path());
            let model = ui.global::<RemoteWorkerModel>();
            model.invoke_open_dialog();
            match before {
                Before::Abandoned => changes.abandon_form(&ui),
                Before::Closed => model.invoke_close_dialog(),
                Before::Nothing => {}
            }
            let mut path = None;
            let answer = match claim {
                Claim::Bundle => {
                    let bundle = staged_fixture(folder.path());
                    path = Some(bundle.path().to_path_buf());
                    Ok(Ok(bundle))
                }
                Claim::Refused => Ok(Err("refused".into())),
                Claim::Lost => Err(Lost::Panicked),
            };
            finish_claim(&ui, &changes, 0, None, "a:7878".into(), answer);

            assert!(changes.form.try_lock().is_ok(), "row {row}");
            let message = ui.global::<MessageModel>();
            match (before, path) {
                (Before::Nothing, Some(path)) => {
                    assert_eq!(message.get_text(), "", "row {row}");
                    assert_eq!(
                        Path::new(model.get_claimed_cert_dir().as_str()),
                        path,
                        "row {row}"
                    );
                    assert!(path.exists(), "row {row}");
                }
                (_, Some(path)) => {
                    assert_eq!(message.get_text(), TOKEN_SPENT, "row {row}");
                    assert_eq!(message.get_kind(), "warning", "row {row}");
                    assert_eq!(model.get_claimed_cert_dir(), "", "row {row}");
                    assert!(!path.exists(), "row {row}");
                }
                (_, None) => {
                    assert_eq!(message.get_text(), "", "row {row}");
                    assert_eq!(model.get_claim_result_text(), "", "row {row}");
                }
            }
        }
    });
}

#[test]
fn a_token_redeemed_during_a_move_is_kept() {
    on_ui_thread(|| {
        for (saved_now, kept) in [(moved(), true), (another(), false)] {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, store) = window_and_store(folder.path());
            let changes = RemoteChanges::for_test(&ui, &store, folder.path());
            saved(&store, Some(paired()));
            saved(&store, Some(saved_now));
            let bundle = staged_fixture(folder.path());
            let path = bundle.path().to_string_lossy().into_owned();
            ui.global::<RemoteWorkerModel>().invoke_open_dialog();
            finish_claim(
                &ui,
                &changes,
                0,
                Some(paired()),
                "192.168.1.20:7878".into(),
                Ok(Ok(bundle)),
            );
            let model = ui.global::<RemoteWorkerModel>();
            let claimed_for = changes
                .form
                .lock()
                .unwrap()
                .staged
                .as_ref()
                .map(|(claimed_for, _)| claimed_for.clone());
            assert_eq!(model.get_claim_result_is_error(), !kept);
            if kept {
                assert_eq!(
                    model.get_claim_result_text(),
                    "Token redeemed. Save to use the new certificates."
                );
                assert_eq!(model.get_claimed_cert_dir(), path.as_str());
                assert_eq!(claimed_for, Some(Some(paired())));
            } else {
                assert_eq!(model.get_claim_result_text(), CHANGED);
                assert_eq!(model.get_claimed_cert_dir(), "");
                assert_eq!(claimed_for, None);
            }
        }
    });
}
