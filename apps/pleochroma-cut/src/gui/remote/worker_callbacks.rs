//! Callbacks of the "Remote coordinator" dialog and the related remote-render controls.
//!
//! They cover save and remove of the one remote endpoint, "Test connection", token
//! enrollment, the global denoise toggle, the live compute-target picker, and the
//! final-picture export switch.

use super::{
    live_compute_target_from_index, live_compute_target_index,
    worker_settings::{endpoint_to_save, same_coordinator},
};
use crate::{
    ConnectionTest, MainWindow, RemoteWorkerModel, SettingsModel, WorkerItem,
    bridge::{
        remote::{
            enroll::{
                self, FolderUse, StagedBundle,
                folders::{self, BundleFolders},
            },
            remote_render,
        },
        render_thread::RenderContext,
    },
    gui::{
        background::{Lost, Question, run_in_background, settled},
        messages::MessageKind,
        remote::RemoteOrchestratorHandle,
        show_toast,
    },
    settings::{LiveComputeTarget, RemoteEndpoint, SettingsPersister, WorkerSettings},
};
use pleochroma_net::client::ConnectionInfo;
use slint::{ComponentHandle, SharedString};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

// ---- Remote endpoint form + "Test connection" + denoise toggle -------------------

/// Wires every callback of the "Remote coordinator" dialog and the global denoise toggle.
///
/// `orchestrator` is the handle `setup_remote_rendering` returns; the denoise toggle needs it (see
/// `setup_denoise_toggle_callback`).
pub fn setup_worker_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    orchestrator: &RemoteOrchestratorHandle,
) {
    let changes = Arc::new(RemoteChanges {
        render_ctx: Arc::clone(render_ctx),
        settings: Arc::clone(settings_store),
        orchestrator: orchestrator.clone(),
        form: Arc::default(),
        folders: Arc::new(BundleFolders::new(&settings_dir())),
    });
    start_folder_upkeep(&changes);
    setup_save_remote_callback(ui, &changes);
    setup_remove_remote_callback(ui, &changes);
    setup_denoise_toggle_callback(ui, render_ctx, settings_store, orchestrator);
    setup_live_compute_target_callback(ui, render_ctx, settings_store);
    setup_contribute_to_final_picture_callback(ui, settings_store);
    setup_claim_token_callback(ui, &changes);
    setup_form_opened_callback(ui, &changes);
    super::pairing::setup_pairing_callbacks(ui, &changes);
    super::use_remote::setup_use_remote_callback(ui, render_ctx, settings_store);
    super::pairing::install_rediscovery(ui, &changes);
    setup_test_worker_connection_callback(ui, settings_store, orchestrator);
    setup_cert_dir_picker_callback(ui);
    super::advanced_in_use::setup_advanced_in_use_callback(ui);
    super::transfer_words::setup_transfer_words_callback(ui);
}

/// Holds the certificate folder of the saved coordinator and removes old orphans. Nothing is
/// swept unless the settings were read cleanly: defaults name no folder.
fn start_folder_upkeep(changes: &RemoteChanges) {
    let saved = changes
        .settings
        .remote_snapshot()
        .1
        .map(|endpoint| endpoint.connection.cert_dir);
    let sweep_at = changes.settings.remote_was_read().then(SystemTime::now);
    if let Err(error) = folders::start_upkeep(Arc::clone(&changes.folders), saved, sweep_at) {
        tracing::warn!("The certificate folders were not tidied: {error}");
    }
}

#[derive(Default)]
struct FormEnrollment {
    request: u64,
    /// The certificates of a redeemed token, with the coordinator saved when it was redeemed.
    staged: Option<(Option<RemoteEndpoint>, StagedBundle)>,
    /// What the edit form was filled with.
    filled: WorkerItem,
}

#[derive(Clone)]
pub(super) struct RemoteChanges {
    render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) settings: Arc<SettingsPersister>,
    orchestrator: RemoteOrchestratorHandle,
    form: Arc<Mutex<FormEnrollment>>,
    folders: Arc<BundleFolders>,
}

#[cfg(test)]
impl RemoteChanges {
    /// The state of a test window; nothing polls. `settings_dir` is the folder of its settings
    /// file.
    pub(super) fn for_test(
        ui: &MainWindow,
        settings: &Arc<SettingsPersister>,
        settings_dir: &Path,
    ) -> Arc<Self> {
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let (timer, orchestrator) = super::setup_remote_rendering(ui, &render_ctx, settings);
        drop(timer);
        Arc::new(Self {
            render_ctx,
            settings: Arc::clone(settings),
            orchestrator,
            form: Arc::default(),
            folders: Arc::new(BundleFolders::new(settings_dir)),
        })
    }
}

impl RemoteChanges {
    pub(super) fn refresh(&self, ui: &MainWindow) {
        self.orchestrator.sync_endpoint(ui, &self.render_ctx);
        crate::gui::render::output_defaults::follow_remote_default_for_tilt(
            ui,
            &self.settings.snapshot().settings,
        );
    }

    pub(super) fn abandon_form(&self, ui: &MainWindow) {
        let retired = {
            let mut form = self.form.lock().unwrap_or_else(PoisonError::into_inner);
            form.request += 1;
            form.staged.take()
        };
        drop(retired);
        let model = ui.global::<RemoteWorkerModel>();
        model.set_claiming_token(false);
        model.set_claim_result_text("".into());
        model.set_claimed_address("".into());
        model.set_claimed_cert_dir("".into());
    }

    /// Checks the folder a Save names on a worker, then calls `done` on the window thread. The
    /// dialog shows that it is saving while the check runs.
    pub(super) fn check_folder(
        ui: &MainWindow,
        cert_dir: PathBuf,
        staged: Option<PathBuf>,
        done: impl FnOnce(&MainWindow, Result<Result<FolderUse, String>, Lost>) + 'static,
    ) {
        ui.global::<RemoteWorkerModel>().set_saving_remote(true);
        run_in_background(
            "remote-save-check",
            ui,
            move || enroll::check_cert_folder(&cert_dir, staged.as_deref(), &settings_dir()),
            move |ui, answer| {
                ui.global::<RemoteWorkerModel>().set_saving_remote(false);
                done(ui, answer);
            },
        );
    }

    pub(super) fn submit(
        &self,
        ui: &MainWindow,
        revision: u64,
        endpoint: Option<RemoteEndpoint>,
        bundle: Option<StagedBundle>,
        finish: impl FnOnce(&MainWindow, Option<String>) + Send + 'static,
    ) {
        ui.global::<RemoteWorkerModel>().set_saving_remote(true);
        let weak = ui.as_weak();
        let changes = self.clone();
        let folders = Arc::clone(&self.folders);
        enroll::commit_settings(
            &self.settings,
            folders,
            revision,
            endpoint,
            bundle,
            move |result| {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.global::<RemoteWorkerModel>().set_saving_remote(false);
                    changes.refresh(&ui);
                    finish(&ui, result.err().map(|error| error.to_string()));
                });
            },
        );
    }
}

pub(super) fn settings_dir() -> PathBuf {
    crate::settings::store::default_settings_path()
        .parent()
        .map_or_default(Path::to_path_buf)
}

fn setup_save_remote_callback(ui: &MainWindow, changes: &RemoteChanges) {
    let changes = changes.clone();
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_save_remote(move |item| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let model = ui.global::<RemoteWorkerModel>();
            if model.get_saving_remote() || model.get_claiming_token() {
                return;
            }
            let (staged, filled, request) = {
                let mut form = changes.form.lock().unwrap_or_else(PoisonError::into_inner);
                (form.staged.take(), form.filled.clone(), form.request)
            };
            let cert_dir = PathBuf::from(item.cert_dir.as_str());
            let staged_path = staged
                .as_ref()
                .map(|(_, bundle)| bundle.path().to_path_buf());
            let changes = changes.clone();
            let save = SaveRequest {
                item,
                filled,
                request,
                staged,
            };
            RemoteChanges::check_folder(&ui, cert_dir, staged_path, move |ui, answer| {
                land_save(ui, &changes, save, answer);
            });
        });
}

/// Remembers what the edit form was filled with, so Save changes only what was edited.
fn setup_form_opened_callback(ui: &MainWindow, changes: &RemoteChanges) {
    let changes = changes.clone();
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>().on_form_opened(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let filled = ui.global::<RemoteWorkerModel>().get_endpoint();
        changes
            .form
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .filled = filled;
    });
}

/// What a Save does with the answer of the folder check.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SaveStep {
    /// Nothing was checked: the staged certificates go back where they were.
    PutBack(String),
    Refuse(String),
    Submit {
        with_bundle: bool,
    },
}

/// `unchanged`: the coordinator saved now is the one the staged certificates were made for.
pub(super) fn save_step(
    answer: Result<Result<FolderUse, String>, Lost>,
    unchanged: bool,
) -> SaveStep {
    match answer {
        Err(lost) => SaveStep::PutBack(lost.sentence("The coordinator could not be saved")),
        Ok(Err(message)) => SaveStep::Refuse(message),
        Ok(Ok(FolderUse::Staged)) if !unchanged => SaveStep::Refuse(
            "The coordinator changed during enrollment. Redeem a new token.".to_owned(),
        ),
        Ok(Ok(folder)) => SaveStep::Submit {
            with_bundle: folder == FolderUse::Staged,
        },
    }
}

/// What the cutter asked to save, while the folder check runs.
struct SaveRequest {
    item: WorkerItem,
    filled: WorkerItem,
    request: u64,
    staged: Option<(Option<RemoteEndpoint>, StagedBundle)>,
}

/// Goes on with a Save once the folder check has answered.
fn land_save(
    ui: &MainWindow,
    changes: &RemoteChanges,
    mut save: SaveRequest,
    answer: Result<Result<FolderUse, String>, Lost>,
) {
    // Read only now: a coordinator that was found at a new address while the check ran is
    // neither overwritten nor a reason to fail.
    let (revision, previous) = changes.settings.remote_snapshot();
    let unchanged = save.staged.as_ref().is_none_or(|(claimed_for, _)| {
        same_coordinator(claimed_for.as_ref(), previous.as_ref())
    });
    match save_step(answer, unchanged) {
        SaveStep::PutBack(words) => {
            let mut form = changes.form.lock().unwrap_or_else(PoisonError::into_inner);
            if form.request == save.request {
                form.staged = save.staged;
            }
            drop(form);
            show_toast(ui, &words, MessageKind::Error);
        }
        SaveStep::Refuse(words) => {
            changes.abandon_form(ui);
            show_toast(ui, &words, MessageKind::Error);
        }
        SaveStep::Submit { with_bundle } => {
            let bundle = if with_bundle {
                save.staged.take().map(|(_, bundle)| bundle)
            } else {
                None
            };
            let endpoint = endpoint_to_save(
                &save.item,
                &save.filled,
                previous.as_ref(),
                bundle.as_ref().map(StagedBundle::path),
            );
            changes.abandon_form(ui);
            changes.submit(ui, revision, Some(endpoint), bundle, |ui, error| {
                let model = ui.global::<RemoteWorkerModel>();
                if let Some(message) = error {
                    show_toast(
                        ui,
                        &format!("Could not save the coordinator. {message}"),
                        MessageKind::Error,
                    );
                } else {
                    model.set_saved_form(!model.get_saved_form());
                    show_toast(ui, "Remote coordinator saved.", MessageKind::Success);
                }
            });
        }
    }
}

fn setup_remove_remote_callback(ui: &MainWindow, changes: &RemoteChanges) {
    let changes = changes.clone();
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>().on_remove_remote(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if ui.global::<RemoteWorkerModel>().get_saving_remote() {
            return;
        }
        let (revision, _) = changes.settings.remote_snapshot();
        changes.abandon_form(&ui);
        let settings = Arc::clone(&changes.settings);
        changes.submit(&ui, revision, None, None, move |ui, error| {
            if let Some(message) = error {
                show_toast(
                    ui,
                    &format!("Could not remove the coordinator. {message}"),
                    MessageKind::Error,
                );
            } else {
                leave_remote_only(ui, &settings);
                show_toast(
                    ui,
                    "Remote coordinator removed. Renders stay local.",
                    MessageKind::Info,
                );
            }
        });
    });
}

/// After the coordinator is gone Remote Only has nobody to work: the choice goes back to
/// Local + Remote, the default, which draws here while no coordinator is set up.
fn leave_remote_only(ui: &MainWindow, settings: &SettingsPersister) {
    if settings.snapshot().settings.live_compute_target != LiveComputeTarget::RemoteOnly {
        return;
    }
    // What a pick does, so the render context and the stored setting change in one handler.
    let index = live_compute_target_index(LiveComputeTarget::Both);
    let model = ui.global::<SettingsModel>();
    model.set_live_compute_target_index(index);
    model.invoke_live_compute_target_changed(index);
}

/// Wires the Render & Output tab's switch for this machine rendering a share of final-picture
/// exports.
///
/// Unlike [`setup_live_compute_target_callback`], this only persists the choice: an export reads
/// the settings snapshot each time it dispatches (`gui::render::render_export::wiring`,
/// `gui::tilt::video_export`), so there is no `RenderContext` field to keep in step.
fn setup_contribute_to_final_picture_callback(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store = settings_store.clone();
    ui.global::<SettingsModel>()
        .on_contribute_to_final_picture_changed(move |on: bool| {
            settings_store.update(|s| s.settings.remote_flags.contribute_to_final_picture = on);
        });
}

/// Wires the global denoise toggle.
fn setup_denoise_toggle_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    orchestrator: &RemoteOrchestratorHandle,
) {
    let settings_store_denoise = settings_store.clone();
    let render_ctx_denoise = render_ctx.clone();
    let orchestrator_denoise = orchestrator.clone();
    let ui_weak_denoise = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_denoise_toggled(move |enabled: bool| {
            // Updates `RenderContext` at once (the local render loop and the remote redraw in
            // `orchestrator::tick::update::redraw_from_epoch` both read it) and persists the
            // choice. Other live render settings take the same two steps (e.g.
            // `on_bounces_changed` in `gui::render::quality`).
            let mut ctx = RenderContext::lock(&render_ctx_denoise);
            ctx.switches.denoise_enabled = enabled;
            // One-shot re-tonemap: a converged accumulation would otherwise never read
            // `denoise_enabled`. See `RenderContext::redisplay_requested`.
            ctx.redisplay_requested = true;
            drop(ctx);
            settings_store_denoise.update(|s| s.settings.lighting_flags.denoise_enabled = enabled);
            if let Some(ui) = ui_weak_denoise.upgrade() {
                // Both switches (this dialog's and the Render & Output tab's) show
                // `denoise_enabled` and only ask for the flip through this callback,
                // so the property must follow the choice or neither switch moves.
                ui.global::<RemoteWorkerModel>()
                    .set_denoise_enabled(enabled);
                // `RemoteOnly` suspends the render loop, so the flag above is never read:
                // force the orchestrator's display path (a no-op in other targets, see
                // `request_redisplay`).
                orchestrator_denoise.request_redisplay(&ui, &render_ctx_denoise);
            }
        });
}

/// Wires `on_test_worker_connection`: probes the candidate address and cert dir on a
/// background thread and publishes the result beside those two values. A wanted answer from
/// the configured coordinator also reaches the live view (`RemoteOrchestratorHandle::reached`).
fn setup_test_worker_connection_callback(
    ui: &MainWindow,
    settings: &Arc<SettingsPersister>,
    orchestrator: &RemoteOrchestratorHandle,
) {
    let ui_weak_test = ui.as_weak();
    let settings = Arc::clone(settings);
    let orchestrator = orchestrator.clone();
    let tests = Question::default();
    ui.global::<RemoteWorkerModel>().on_test_worker_connection(
        move |address: SharedString, cert_dir: SharedString| {
            let Some(ui) = ui_weak_test.upgrade() else {
                return;
            };
            ui.global::<RemoteWorkerModel>()
                .set_connection_test(ConnectionTest {
                    address: address.clone(),
                    cert_dir: cert_dir.clone(),
                    running: true,
                    is_error: false,
                    text: SharedString::default(),
                });
            let worker = WorkerSettings {
                address: address.to_string(),
                cert_dir: cert_dir.to_string(),
                ..WorkerSettings::default()
            };
            let revision = settings.remote_revision();
            let asked = tests.ask();
            let settings = Arc::clone(&settings);
            let orchestrator = orchestrator.clone();
            run_in_background(
                "remote-connection-test",
                &ui,
                move || {
                    remote_render::test_connection(&worker).map_err(|error| error.to_string())
                },
                move |ui, answer| {
                    // A saved change has cleared the value already.
                    let wanted = asked.still_wanted() && settings.remote_revision() == revision;
                    if wanted && let Ok(Ok(info)) = &answer {
                        orchestrator.reached(&address, &cert_dir, info.render.is_some());
                    }
                    land_connection_test(ui, (address, cert_dir), wanted, answer);
                },
            );
        },
    );
}

/// The text of a finished test and whether it is an error.
fn test_verdict(answer: Result<Result<ConnectionInfo, String>, Lost>) -> (String, bool) {
    match answer {
        Ok(Ok(info)) => (
            format!(
                "Compatible: {} (protocol v{}){}",
                backend_label(info.render.as_ref()),
                info.protocol_version,
                source_note(info.source_hashes_differ)
            ),
            false,
        ),
        Ok(Err(words)) => (words, true),
        Err(lost) => (lost.sentence("The connection could not be tested"), true),
    }
}

/// Shows the answer beside the address and folder it was asked for.
fn land_connection_test(
    ui: &MainWindow,
    (address, cert_dir): (SharedString, SharedString),
    wanted: bool,
    answer: Result<Result<ConnectionInfo, String>, Lost>,
) {
    if !wanted {
        return;
    }
    let (text, is_error) = test_verdict(answer);
    ui.global::<RemoteWorkerModel>()
        .set_connection_test(ConnectionTest {
            address,
            cert_dir,
            running: false,
            is_error,
            text: text.into(),
        });
}

/// What "Test connection" adds to its result when both sides run the same version built from
/// different source trees: pairing works, but the two may behave differently.
const fn source_note(source_hashes_differ: bool) -> &'static str {
    if source_hashes_differ {
        ". Same version, but built from other source code."
    } else {
        ""
    }
}

/// Wires the native folder picker for `form_cert_dir` (the "Browse..." button beside the
/// certificate-bundle-folder field in `remote_worker_dialog.slint`).
///
/// Only fills the field; the form's save and test actions validate it, whichever way the
/// folder was typed, pasted, or claimed via enrollment token.
///
/// The dialog runs off the UI thread through `gui::pickers::pick`. Slint cannot await a
/// value-returning callback, so `on_pick_cert_dir` is void (`ui/models/remote_worker.slint`):
/// this closure pushes the chosen folder into `RemoteWorkerModel.picked_cert_dir`, and
/// `RemoteWorkerDialog`'s `changed picked_cert_dir` handler copies it into `form_cert_dir`.
/// Left unchanged when the user cancels.
fn setup_cert_dir_picker_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<RemoteWorkerModel>()
        .on_pick_cert_dir(move |current: slint::SharedString| {
            use crate::gui::pickers::{PickerKind, PickerRequest, pick};

            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // Cleared before the dialog opens: Slint `changed` handlers do not fire for a
            // same-value write, so re-picking the folder already held would be dropped.
            // Clearing first makes the completion below a real `"" -> <folder>` change.
            ui.global::<RemoteWorkerModel>()
                .set_picked_cert_dir("".into());
            let request = PickerRequest {
                kind: PickerKind::PickFolder,
                title: None,
                filters: Vec::new(),
                default_file_name: None,
                start_at: Some(std::path::PathBuf::from(current.as_str())),
            };
            pick(&ui, request, |ui, picked| {
                if let Some(path) = picked {
                    ui.global::<RemoteWorkerModel>()
                        .set_picked_cert_dir(path.display().to_string().into());
                }
            });
        });
}

/// Wires the "Live Compute" picker (the Render tab's Local/Remote/Local+Remote pills).
///
/// Updates `RenderContext` and persists the choice, the same two steps as `on_denoise_toggled`.
/// The orchestrator reads the target at its next settle (`RenderContext::live_compute_target`).
/// An actual change while an epoch is live releases it (`RenderContext::release_remote`): local
/// claims indices from the epoch's cursor while combining, so switching mid-epoch would
/// re-trace indices already taken, and `RemoteOnly` <-> `Both` changes who owns the display.
/// The orchestrator cancels the epoch's remote lane on its next tick.
fn setup_live_compute_target_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let settings_store_compute = settings_store.clone();
    let render_ctx_compute = render_ctx.clone();
    ui.global::<SettingsModel>()
        .on_live_compute_target_changed(move |index: i32| {
            let target = live_compute_target_from_index(index);
            {
                let mut ctx = RenderContext::lock(&render_ctx_compute);
                if ctx.live_compute_target != target
                    && (ctx.remote.active || ctx.live_epoch.is_some())
                {
                    ctx.release_remote();
                }
                ctx.live_compute_target = target;
            }
            settings_store_compute.update(|s| s.settings.live_compute_target = target);
        });
}

/// Wires Redeem: claims the token at the enrollment address and writes the certificate bundle
/// (`bridge::remote::enroll` says where and why the folder is not asked for).
///
/// The claim blocks on the network, so it runs as the background job "worker-enrollment". The
/// token is moved into that job and is neither logged nor stored; the dialog clears its field
/// on success.
fn setup_claim_token_callback(ui: &MainWindow, changes: &RemoteChanges) {
    let ui_weak = ui.as_weak();
    let changes = changes.clone();
    ui.global::<RemoteWorkerModel>().on_claim_token(
        move |enroll_addr: slint::SharedString, token: slint::SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let model = ui.global::<RemoteWorkerModel>();
            if model.get_saving_remote() {
                return;
            }
            changes.abandon_form(&ui);
            model.set_claiming_token(true);
            let request = changes
                .form
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .request;
            let claimed_for = changes.settings.remote_snapshot().1;
            let suggested_address = enroll::suggested_serve_address(enroll_addr.as_str());
            let changes = changes.clone();
            run_in_background(
                "worker-enrollment",
                &ui,
                move || {
                    enroll::claim_and_write_bundle(
                        token.as_str(),
                        enroll_addr.as_str(),
                        &settings_dir(),
                    )
                },
                move |ui, answer| {
                    finish_claim(ui, &changes, request, claimed_for, suggested_address, answer);
                },
            );
        },
    );
}

/// Told when certificates arrive for a form that is gone: the token behind them is used up.
const TOKEN_SPENT: &str = "The certificates arrived after you closed the form and were dropped. \
                           A token works once: ask for a new one to try again.";

/// Whether nobody waits for the answer of request number `request` any more.
const fn abandoned(request: u64, current: u64, dialog_open: bool) -> bool {
    request != current || !dialog_open
}

fn finish_claim(
    ui: &MainWindow,
    changes: &RemoteChanges,
    request: u64,
    claimed_for: Option<RemoteEndpoint>,
    address: String,
    answer: Result<Result<StagedBundle, String>, Lost>,
) {
    let mut form = changes.form.lock().unwrap_or_else(PoisonError::into_inner);
    let model = ui.global::<RemoteWorkerModel>();
    if abandoned(request, form.request, model.get_dialog_open()) {
        drop(form);
        if let Ok(Ok(bundle)) = answer {
            drop(bundle);
            show_toast(ui, TOKEN_SPENT, MessageKind::Warning);
        }
        return;
    }
    let saved_now = changes.settings.remote_snapshot().1;
    let unchanged = same_coordinator(claimed_for.as_ref(), saved_now.as_ref());
    model.set_claiming_token(false);
    match claim_result(unchanged, answer) {
        Ok(bundle) => {
            let path = bundle.path().to_string_lossy().as_ref().into();
            form.staged = Some((claimed_for, bundle));
            drop(form);
            model.set_claim_result_is_error(false);
            model.set_claim_result_text("Token redeemed. Save to use the new certificates.".into());
            model.set_claimed_address(address.into());
            model.set_claimed_cert_dir(path);
        }
        Err(message) => {
            drop(form);
            model.set_claim_result_is_error(true);
            model.set_claim_result_text(message.into());
        }
    }
}

fn claim_result<T>(unchanged: bool, answer: Result<Result<T, String>, Lost>) -> Result<T, String> {
    if !unchanged {
        return Err("The coordinator changed during enrollment. Redeem a new token.".to_owned());
    }
    settled(answer, "The token could not be redeemed")
}

/// Human-readable description of what a connected server can render.
///
/// Takes the whole `Option`, because a server may have no render capacity: a worker built
/// without its `worker` feature advertises `render: None`, and the label says so plainly
/// rather than implying a renderer.
pub(super) fn backend_label(render: Option<&pleochroma_net::messages::RenderCapability>) -> String {
    match render.map(|r| &r.backend) {
        Some(pleochroma_net::messages::Backend::Cpu { threads }) => {
            format!("CPU, {}", counted(*threads, "thread"))
        }
        Some(pleochroma_net::messages::Backend::Gpu { adapter }) => format!("GPU ({adapter})"),
        Some(pleochroma_net::messages::Backend::Coordinator { workers, .. }) => {
            coordinator_label(*workers)
        }
        None => "library only (no render capacity)".to_string(),
    }
}

/// "coordinator (N workers)" -- what "served by" names a coordinator, counting the
/// workers joined to it (its own `--render` lane, if any, is not a worker).
fn coordinator_label(workers: u32) -> String {
    format!("coordinator ({})", counted(workers, "worker"))
}

/// `count` with `noun`, which takes an "s" for every count but 1: "1 thread", "8 threads".
fn counted(count: u32, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

#[cfg(test)]
mod tests;
