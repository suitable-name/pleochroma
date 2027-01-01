//! Window checks of behaviour the other checks did not pin: the saved values of a stopped
//! coordinator, the restart notices of three pages, a join that ends or cannot start, the Tools
//! page, the name field and the one-time code dialogs. They wire the real pages to a fake
//! coordinator and assert properties, files and the calls the backend received, never pixels.

use crate::gui_parts::{Check, expect, labelled, until, window};
use pleochroma_net::admin::status::SettingField;
use pleochroma_worker::{
    cli::JoinArgs,
    control::{
        backend::{
            CoordinatorEvent, CoordinatorState, CoordinatorStatus, PeerRole, SettingsPatch, TokenId,
        },
        status::StartValues,
    },
    gui::{
        app::{
            ActiveBackend, AppWindow, LibraryState, RenderState, SettingsState, ShellState,
            ToolsState, WorkerModeState,
        },
        pages::{
            self, library, render, settings as settings_page, settings_remote_admin, tools,
            worker_mode::{self, JoinStarter, RunningJoin},
        },
        util::{clipboard_thread, timer},
    },
    join::{JoinPhase, JoinStatus},
    pki,
    settings::{self, CoordinatorSettings, RenderChoice, RunMode},
    test_support::{TempDir, gui::FakeBackend, server::empty_library},
};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    path::Path,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use uiprobe::prelude::*;

/// Every check of this file, in the order it runs.
pub const CHECKS: [Check; 14] = [
    (
        "saved_a_stopped_coordinator_keeps_the_saved_own_lane_controls",
        stopped_controls_show_saved,
    ),
    (
        "saved_settings_render_and_library_agree_on_what_waits_for_a_restart",
        three_pages_share_the_restart_notice,
    ),
    (
        "saved_remote_switches_and_note_show_what_the_coordinator_saved",
        remote_switches_and_note,
    ),
    (
        "saved_a_change_made_elsewhere_raises_the_local_strip",
        outside_change_raises_the_strip,
    ),
    (
        "saved_a_join_that_ends_by_itself_offers_the_ways_forward",
        join_that_ends_offers_the_ways_forward,
    ),
    (
        "saved_a_rejoin_at_start_without_a_certificate_says_so",
        rejoin_without_a_certificate,
    ),
    (
        "saved_a_claim_whose_save_failed_joins_nothing",
        failed_claim_joins_nothing,
    ),
    (
        "saved_the_hardware_line_is_the_joins_own_without_a_coordinator",
        hardware_line_of_the_join,
    ),
    (
        "saved_an_existing_picture_is_asked_about_before_the_render",
        existing_picture_is_asked_about,
    ),
    (
        "saved_cancel_says_cancelling_until_the_end",
        cancel_says_cancelling,
    ),
    (
        "saved_each_engine_keeps_its_sample_count",
        engines_keep_their_samples,
    ),
    (
        "saved_an_empty_name_goes_back_to_the_computers_name",
        empty_name_is_sent,
    ),
    (
        "saved_a_used_access_code_ends_the_dialog_and_clears_the_clipboard",
        used_code_ends_the_dialog,
    ),
    (
        "saved_the_add_dialog_follows_new_code_claim_and_expiry",
        add_dialog_states,
    ),
];

fn fail(e: impl std::fmt::Display) -> Finding {
    Finding::simple("pages", e.to_string())
}

/// A settings store in a temp folder; drops back to defaults and the real joins.
struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let _ = settings::init(dir.join("coordinator.toml"));
        Self { dir }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        worker_mode::use_real_joins();
        let _ = settings::init(self.dir.join("defaults.toml"));
    }
}

fn save(change: impl FnOnce(&mut CoordinatorSettings)) -> Result<(), Finding> {
    settings::update(change).map_err(fail)
}

fn fake(state: CoordinatorState, edit: impl FnOnce(&mut CoordinatorStatus)) -> Arc<FakeBackend> {
    let backend = Arc::new(FakeBackend::new(state.clone()));
    let mut status = CoordinatorStatus::minimal("Garage", "0", 45, state);
    edit(&mut status);
    backend.set_status(status);
    backend
}

fn start_feed(window: &AppWindow, active: &ActiveBackend) {
    pages::wire_page_source(window);
    timer::start_feed(Duration::from_millis(200), active);
}

fn stopped_controls_show_saved() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7c-stopped-controls");
    save(|s| {
        s.wizard.render = true;
        s.render_mode = RenderChoice::Cpu;
        s.render_threads = 12;
    })?;
    let active = ActiveBackend::new(fake(CoordinatorState::Stopped, |_| {}));
    let window = window(2)?;
    render::wire(&window, &active);
    start_feed(&window, &active);
    pump(1200);
    let state = window.global::<RenderState>();
    expect(
        state.get_own_enabled() && state.get_own_mode() == 2 && state.get_own_threads() == 12,
        "a stopped coordinator does not show the saved own lane",
    )
}

/// The saved library and render mode are not the running ones: all three pages say so.
fn three_pages_share_the_restart_notice() -> Result<(), Finding> {
    let fixture = Fixture::new("t7c-shared-notice");
    let started = StartValues::of_settings(&settings::current(), Path::new(""))
        .ok_or_else(|| fail("the test settings cannot start a coordinator"))?;
    let file = empty_library(&fixture.dir, "library.sqlite");
    let chosen = file.clone();
    save(move |s| s.library = Some(chosen))?;
    let backend = fake(CoordinatorState::Running, |status| {
        status.settings_differ = vec![SettingField::RenderMode];
    });
    backend.set_start_values(Some(started));
    let active = ActiveBackend::new(backend.clone());
    let window = window(4)?;
    settings_page::wire(&window, &active);
    render::wire(&window, &active);
    library::wire(&window, &active);
    let note = window.global::<SettingsState>().get_restart_note();
    expect(
        note.contains("Render mode") && note.contains("Library file"),
        "the Settings strip does not name the waiting settings",
    )?;
    expect(
        window.global::<RenderState>().get_restart_note()
            == "Takes effect after a restart of Garage: Render mode.",
        "the Render computers note differs from the Settings strip",
    )?;
    let library_state = window.global::<LibraryState>();
    expect(
        library_state.get_restart_pending()
            && library_state.get_pending_text().as_str() == file.to_string_lossy(),
        "the Library page does not show the saved library that waits",
    )?;
    backend.set_start_values(StartValues::of_settings(
        &settings::current(),
        Path::new(""),
    ));
    start_feed(&window, &active);
    until("the Library notice goes after the restart", || {
        !library_state.get_restart_pending()
    })?;
    expect(
        !library_state.get_restart_pending(),
        "the Library notice stayed although the running library is the saved one",
    )
}

fn remote_switches_and_note() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7c-remote-switches");
    let backend = fake(CoordinatorState::Running, |status| {
        status.allow_pairing = true;
        status.discovery = true;
        status.saved_settings = Some(SettingsPatch {
            allow_pairing: Some(false),
            discovery: Some(false),
            ..SettingsPatch::default()
        });
        status.settings_differ = vec![SettingField::MaxJobMemory];
    });
    let window = window(5)?;
    window.global::<ShellState>().set_remote(true);
    let active = ActiveBackend::new(backend);
    settings_page::wire(&window, &active);
    start_feed(&window, &active);
    pump(900);
    let state = window.global::<SettingsState>();
    expect(
        !state.get_remote_allow_pairing() && !state.get_remote_discovery(),
        "a remote switch shows the running value or snapped back",
    )?;
    expect(
        state.get_restart_note() == "Takes effect after a restart of Garage: Memory per job.",
        "the note does not name the coordinator and what it compared",
    )
}

fn outside_change_raises_the_strip() -> Result<(), Finding> {
    const WAITING: &str = "Takes effect after a restart of Garage: Job retention.";
    let _fixture = Fixture::new("t7c-outside-change");
    let backend = fake(CoordinatorState::Running, |_| {});
    let window = window(5)?;
    let active = ActiveBackend::new(backend.clone());
    settings_page::wire(&window, &active);
    let before = timer::deliveries();
    start_feed(&window, &active);
    let state = window.global::<SettingsState>();
    until("the initial Settings snapshot arrives", || {
        timer::deliveries() != before
    })?;
    let initial_note = state.get_restart_note();
    expect(
        !state.get_restart_needed() && initial_note.is_empty(),
        &format!("the initial Settings snapshot has a restart notice: {initial_note:?}"),
    )?;

    let clean = CoordinatorStatus::minimal("Garage", "0", 45, CoordinatorState::Running);
    let mut changed = clean.clone();
    changed.settings_differ = vec![SettingField::JobRetentionDays];
    backend.set_status(changed);
    until("the strip appears for the change made elsewhere", || {
        state.get_restart_needed()
    })?;
    let note = state.get_restart_note();
    expect(
        note == WAITING,
        &format!("expected the restart note {WAITING:?}, got {note:?}"),
    )?;

    let before_restore = timer::deliveries();
    backend.set_status(clean);
    until("the strip clears when the setting is restored", || {
        timer::deliveries() != before_restore && !state.get_restart_needed()
    })?;
    let note = state.get_restart_note();
    expect(
        note.is_empty(),
        &format!("the restart note stayed after restoring the setting: {note:?}"),
    )
}

/// A join that reports one phase and adapter for ever.
struct FakeJoin {
    phase: JoinPhase,
    error: &'static str,
    adapter: &'static str,
}

impl RunningJoin for FakeJoin {
    fn status(&self) -> JoinStatus {
        JoinStatus {
            phase: self.phase,
            error: self.error.to_owned(),
            slots: Vec::new(),
            joined_address: String::new(),
            joined_for: None,
            adapter: self.adapter.to_owned(),
        }
    }

    fn stop(&self) {}

    fn is_finished(&self) -> bool {
        false
    }
}

/// Puts a starter in place that counts the joins it starts.
fn install_joins(phase: JoinPhase, error: &'static str, adapter: &'static str) -> Rc<Cell<u32>> {
    let joins = Rc::new(Cell::new(0));
    let counted = Rc::clone(&joins);
    let starter: JoinStarter = Box::new(move |_args: &JoinArgs| -> Box<dyn RunningJoin> {
        counted.set(counted.get() + 1);
        Box::new(FakeJoin {
            phase,
            error,
            adapter,
        })
    });
    worker_mode::use_starter(starter);
    joins
}

/// The Help another coordinator page on a coordinator in `state`, its shell stopped.
fn worker_page(state: CoordinatorState) -> Result<(AppWindow, Rc<Cell<u32>>), Finding> {
    let window = window(7)?;
    let active = ActiveBackend::new(fake(state, |_| {}));
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    let shell = window.global::<ShellState>();
    shell.set_running(false);
    shell.set_busy(false);
    let presses = Rc::new(Cell::new(0));
    let counted = Rc::clone(&presses);
    shell.on_stop_start(move || counted.set(counted.get() + 1));
    Ok((window, presses))
}

/// Saves a coordinator to rejoin, with a real worker certificate in the folder.
fn save_connection(fixture: &Fixture) -> Result<(), Finding> {
    let pki_dir = fixture.dir.join("pki");
    pki::init(&pki_dir).map_err(fail)?;
    let bundle = fixture.dir.join("bundle");
    pki::issue_client_with_role(&pki_dir, "render-1", &bundle, PeerRole::Worker).map_err(fail)?;
    save(move |s| {
        s.worker_coordinator = vec!["127.0.0.1:1".to_owned()];
        s.worker_cert_dir = Some(bundle);
    })
}

fn join_that_ends_offers_the_ways_forward() -> Result<(), Finding> {
    const REASON: &str = "The certificate could not be used.";
    let fixture = Fixture::new("t7c-join-ends");
    save_connection(&fixture)?;
    let joins = install_joins(JoinPhase::Stopped, REASON, "");
    let (window, presses) = worker_page(CoordinatorState::Stopped)?;
    let state = window.global::<WorkerModeState>();
    worker_mode::show_join_check_passed();
    until("the ended join shows its problem", || {
        state.get_page_error() == REASON
    })?;
    until("the saved connection is shown", || {
        !state.get_saved_text().is_empty()
    })?;
    pump(300);
    expect(
        !labelled(&window, &format!("Problem: {REASON}")).is_empty()
            && !labelled(&window, "Try again").is_empty(),
        "the problem and Try again are not shown",
    )?;
    expect(
        !labelled(&window, "Run a coordinator on this computer again").is_empty(),
        "the page does not offer to run a coordinator here again",
    )?;
    expect(
        settings::current().run == RunMode::Worker && presses.get() == 0,
        "the run mode went back to here by itself",
    )?;
    state.invoke_retry();
    until("Try again starts another join", || joins.get() == 2)?;
    expect(joins.get() == 2, "the page kept hold of the ended join")
}

fn rejoin_without_a_certificate() -> Result<(), Finding> {
    let fixture = Fixture::new("t7c-rejoin");
    let missing = fixture.dir.join("gone");
    save(move |s| {
        s.run = RunMode::Worker;
        s.worker_coordinator = vec!["127.0.0.1:1".to_owned()];
        s.worker_cert_dir = Some(missing);
    })?;
    let joins = install_joins(JoinPhase::Joined, "", "");
    let (window, _presses) = worker_page(CoordinatorState::Stopped)?;
    let state = window.global::<WorkerModeState>();
    worker_mode::resume_if_saved(&window);
    until("the missing certificate is told", || {
        state
            .get_page_error()
            .starts_with("No certificate for this computer was found.")
    })?;
    pump(300);
    expect(
        joins.get() == 0 && settings::current().run == RunMode::Worker,
        "a join started without a certificate or the mode changed",
    )?;
    expect(
        !labelled(&window, &format!("Problem: {}", state.get_page_error())).is_empty(),
        "the problem of the rejoin is not drawn",
    )
}

fn failed_claim_joins_nothing() -> Result<(), Finding> {
    const REASON: &str = "The connection could not be saved: the disk is full.";
    let fixture = Fixture::new("t7c-failed-claim");
    save_connection(&fixture)?;
    let joins = install_joins(JoinPhase::Joined, "", "");
    let (window, presses) = worker_page(CoordinatorState::Stopped)?;
    let state = window.global::<WorkerModeState>();
    worker_mode::show_claim_failed(true, REASON);
    until("the failed save is shown", || {
        state.get_page_error() == REASON
    })?;
    pump(900);
    expect(
        joins.get() == 0 && presses.get() == 0 && settings::current().run == RunMode::Here,
        "a claim whose save failed went on to join the old coordinator",
    )?;
    expect(
        state.get_page_error() == REASON,
        "the problem of the failed save was wiped",
    )
}

fn hardware_line_of_the_join() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7c-hardware");
    let joins = install_joins(JoinPhase::Joined, "", "Radeon 780M");
    let (window, _presses) = worker_page(CoordinatorState::Stopped)?;
    let state = window.global::<WorkerModeState>();
    worker_mode::show_join_check_passed();
    until("the join starts", || joins.get() == 1)?;
    pump(500);
    let expected = format!("Radeon 780M \u{b7} {} threads", state.get_max_threads());
    expect(
        state.get_hardware().as_str() == expected,
        "the hardware line is not the join's card and this computer's threads, once",
    )
}

fn existing_picture_is_asked_about() -> Result<(), Finding> {
    let dir = TempDir::new("t7c-overwrite");
    let scene = dir.join("scene.json");
    let out = dir.join("shot.png");
    std::fs::write(&scene, "{}").map_err(fail)?;
    std::fs::write(&out, "an earlier picture").map_err(fail)?;
    let active = ActiveBackend::new(fake(CoordinatorState::Running, |_| {}));
    let window = window(8)?;
    tools::wire(&window, &active);
    let state = window.global::<ToolsState>();
    state.set_scene_path(scene.to_string_lossy().into_owned().into());
    state.set_out_path(out.to_string_lossy().into_owned().into());
    state.set_width_text("8".into());
    state.set_height_text("8".into());
    state.set_samples_text("4".into());
    state.invoke_start_render();
    until("the question is asked", || {
        state.get_error().contains("shot.png already exists")
    })?;
    pump(300);
    expect(!state.get_rendering(), "the render started without a yes")?;
    expect(
        std::fs::read_to_string(&out).map_err(fail)? == "an earlier picture",
        "the earlier picture was touched before the yes",
    )
}

fn cancel_says_cancelling() -> Result<(), Finding> {
    let active = ActiveBackend::new(fake(CoordinatorState::Running, |_| {}));
    let window = window(8)?;
    tools::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<ToolsState>();
    let cancel = tools::show_render_running(&window);
    expect(
        state.get_status().starts_with("Rendering"),
        "a running render does not say so",
    )?;
    state.invoke_cancel_render();
    expect(
        cancel.load(Ordering::Relaxed) && state.get_status().starts_with("Cancelling\u{2026}"),
        "Cancel does not set the flag and say Cancelling at once",
    )?;
    pump(900);
    expect(
        state.get_rendering() && state.get_status().starts_with("Cancelling\u{2026}"),
        "the page left Cancelling before the render ended",
    )
}

fn engines_keep_their_samples() -> Result<(), Finding> {
    let active = ActiveBackend::new(fake(CoordinatorState::Running, |_| {}));
    let window = window(8)?;
    tools::wire(&window, &active);
    let state = window.global::<ToolsState>();
    state.invoke_engine_picked(0);
    state.set_samples_text("512".into());
    state.invoke_engine_picked(1);
    state.set_samples_text("8".into());
    state.invoke_engine_picked(0);
    expect(
        state.get_samples_text() == "512",
        "the Path-Traced count was lost",
    )?;
    state.invoke_engine_picked(1);
    expect(
        state.get_samples_text() == "8",
        "the Ray-Traced count was lost",
    )
}

fn empty_name_is_sent() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7c-empty-name");
    save(|s| "Studio".clone_into(&mut s.name))?;
    let backend = fake(CoordinatorState::Running, |_| {});
    let window = window(5)?;
    let active = ActiveBackend::new(backend.clone());
    settings_page::wire(&window, &active);
    let state = window.global::<SettingsState>();
    let blanks = || {
        backend
            .calls()
            .iter()
            .filter(|call| call.contains("display_name: Some(\"\")"))
            .count()
    };
    state.invoke_set_text("name".into(), "".into());
    until("this computer's blank name is sent", || blanks() == 1)?;
    window.global::<ShellState>().set_remote(true);
    state.invoke_page_opened();
    state.invoke_remote_set_name("  ".into());
    until("the remote's blank name is sent", || blanks() == 2)?;
    expect(blanks() == 2, "a blank name was not sent exactly once each")
}

fn used_code_ends_the_dialog() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7c-used-code");
    let backend = fake(CoordinatorState::Running, |_| {});
    backend.set_code_lifetime(180);
    let window = window(5)?;
    let active = ActiveBackend::new(backend.clone());
    settings_page::wire(&window, &active);
    let state = window.global::<SettingsState>();
    state.invoke_create_code(1, "".into());
    until("the access code dialog opens", || state.get_dialog() == 4)?;
    settings_remote_admin::show_code_copied();
    let before = clipboard_thread::clears_asked_for_test();
    backend.push_event(&CoordinatorEvent::TokenClaimed {
        id: Some(TokenId(1)),
        role: PeerRole::Admin,
        fingerprint: "ab".repeat(32),
        peer: "10.0.0.9:4000".parse().map_err(fail)?,
    });
    until("the used code ends the dialog", || state.get_dialog() == 0)?;
    expect(
        state.get_code_link_shown().is_empty() && !state.get_code_expired(),
        "the used code left its link or reads as expired",
    )?;
    expect(
        clipboard_thread::clears_asked_for_test() == before + 1,
        "the copied link was not cleared from the clipboard",
    )
}

fn add_dialog_states() -> Result<(), Finding> {
    let backend = fake(CoordinatorState::Running, |_| {});
    backend.set_code_lifetime(180);
    let window = window(2)?;
    let active = ActiveBackend::new(backend.clone());
    render::wire(&window, &active);
    start_feed(&window, &active);
    let state = window.global::<RenderState>();
    let cancels = || {
        backend
            .calls()
            .iter()
            .filter(|call| *call == "cancel_token:1")
            .count()
    };
    state.invoke_add_requested();
    until("a code waits", || state.get_add_phase() == 1)?;
    state.invoke_add_new_code();
    until("the replaced code is cancelled", || {
        cancels() == 1 && state.get_add_phase() == 1
    })?;
    backend.push_event(&CoordinatorEvent::TokenClaimed {
        id: Some(TokenId(1)),
        role: PeerRole::Worker,
        fingerprint: "ab".repeat(32),
        peer: "10.0.0.9:4000".parse().map_err(fail)?,
    });
    until("the computer is connected", || state.get_add_phase() == 2)?;
    expect(
        state.get_add_from() == "10.0.0.9" && cancels() == 1,
        "a used code was cancelled or names the wrong computer",
    )?;
    backend.set_code_lifetime(0);
    state.invoke_add_new_code();
    until("a code with no time left ends", || {
        state.get_add_phase() == 3
    })?;
    expect(
        state.get_add_link_shown().is_empty(),
        "an expired code still shows its link",
    )
}
