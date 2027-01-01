//! What the Help another coordinator page ([`super::worker_mode`]) decides without the window:
//! reading the pasted link, claiming it, the saved connection and choices as words and join
//! arguments, the status texts, and the two small state machines (what to do with this
//! computer's coordinator while it helps, and how a claim is committed).

use super::{worker_claim::Ticket, worker_join::Claimer};
use crate::{
    cli::{ComputeMode, JoinArgs},
    gui::{
        local,
        util::{
            claims::PendingClaim,
            text::duration_text as uptime_text,
            write_queue::{WriteQueue, Writes},
        },
    },
    join::{self, JoinStatus, SlotPhase},
    settings::{self, CoordinatorSettings, RenderChoice},
};
use pleochroma_net::{
    enroll::ClaimedBundle,
    messages::{PeerRole, adaptive::PayloadChoice},
    pairing::PairingLink,
};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::mpsc,
};

/// The most slots the stepper offers.
pub(super) const MAX_SLOTS: i32 = 16;

/// What the page says about a link made for a phone or a viewer.
const VIEWER_LINK: &str =
    "This code is for a phone or a viewer. On the coordinator, choose Add a render computer.";

/// What the page says about a monitor or administrator link.
const MANAGER_LINK: &str = "This code is for managing a coordinator, not for lending render power. On the coordinator, choose Add a render computer.";

/// What the pasted text is.
pub(super) enum LinkCheck {
    /// Nothing pasted.
    Empty,
    /// A worker link.
    Worker(Box<PairingLink>),
    /// Not usable; the reason in plain words.
    Problem(String),
}

/// What a claim hands back: where the coordinator is, what it is called, and the certificate
/// it issued (not written yet).
pub(super) struct Claim {
    /// The coordinator's render-computer addresses (`ip:port`), the one that answered first.
    pub(super) addresses: Vec<String>,
    /// The coordinator's name, or empty.
    pub(super) name: String,
    /// The certificate folder the bundle goes to.
    pub(super) folder: PathBuf,
    bundle: ClaimedBundle,
}

impl Claim {
    /// Writes the certificate into its folder all or nothing. Every other file of the folder stays.
    pub(super) fn write_certificate(&self) -> Result<(), String> {
        let access = crate::enroll_client::BundleAccess::acquire(&self.folder)
            .map_err(|error| format!("The certificate could not be saved: {error}."))?;
        if let Some(problem) = foreign_certificate(join::bundle_role_with(&access).ok()) {
            return Err(problem);
        }
        access
            .publish(&self.bundle)
            .map_err(|error| format!("The certificate could not be saved: {error}."))
    }
}

/// Redeems the link's code against its coordinator. Nothing is written: the certificate is
/// written by [`Claim::write_certificate`] once the connection is saved.
pub(super) fn claim(
    link: &PairingLink,
    folder: PathBuf,
    redeem: &Claimer,
) -> Result<Claim, String> {
    let enroll_addrs: Vec<SocketAddr> = link
        .addrs
        .iter()
        .map(|addr| SocketAddr::new(addr.ip(), link.enroll_port))
        .collect();
    let outcome = redeem(link.token(), &enroll_addrs)?;
    // The address that answered goes first; the others stay as spares.
    let answered = outcome.addr.ip();
    let mut addrs = link.addrs.clone();
    addrs.sort_by_key(|addr| addr.ip() != answered);
    Ok(Claim {
        addresses: addrs.iter().map(ToString::to_string).collect(),
        name: link.name.clone(),
        folder,
        bundle: outcome.bundle,
    })
}

/// What the claim thread reports.
pub(super) struct Outcome {
    /// Whether the code was redeemed (the link is then of no use any more).
    pub(super) spent: bool,
    /// Whether the connection and the certificate are saved.
    pub(super) result: Result<(), String>,
}

/// What a claim that was given up before its code was redeemed reports.
const GIVEN_UP: &str = "The connection was cancelled. The code is not used.";

/// The certificate folder of the settings as they are after the writes queued before.
fn queued_cert_dir(writes: &WriteQueue) -> Result<PathBuf, String> {
    let (send, folder) = mpsc::channel();
    writes
        .write("worker-claim-folder", move || {
            let _ = send.send(cert_dir_for(&settings::current()));
        })
        .map_err(|e| format!("Could not start the work: {e}"))?;
    folder
        .recv()
        .map_err(|_| "Could not read the settings.".to_owned())
}

/// The checks and the network part of [`claim_and_commit`]. No code is redeemed once the
/// quit has begun or nobody wants the claim of `ticket` any more.
fn redeem_if_wanted(
    link: &PairingLink,
    redeem: &Claimer,
    pending: &PendingClaim,
    ticket: &Ticket,
    writes: &WriteQueue,
) -> Result<Claim, String> {
    let folder = queued_cert_dir(writes)?;
    if let Some(problem) = folder_conflict(&folder) {
        return Err(problem);
    }
    if let Err(e) = crate::enroll_client::check_bundle_folder(&folder) {
        return Err(format!(
            "The certificate cannot be saved in {}: {e}. Choose another folder. The code is not \
             used.",
            folder.display()
        ));
    }
    if pending.is_closing() || !ticket.redeem_wanted() {
        return Err(GIVEN_UP.to_owned());
    }
    claim(link, folder, redeem)
}

/// Everything the Connect button does that waits for the network or the disk, in one place:
/// refuse a folder with another purpose and redeem the code on the calling (helper) thread,
/// then save the connection and the certificate ([`commit_claim`]) as one write on `writes`,
/// so no other settings write lands between the save and its undoing. A link asked for after
/// this one that is saved already stays ([`Ticket::save_if_newest`]). `report` gets the
/// outcome, from either thread. `pending` ends once the save is queued, so the quit waits
/// for a claim until then.
pub(super) fn claim_and_commit(
    link: &PairingLink,
    redeem: &Claimer,
    pending: PendingClaim,
    ticket: &Ticket,
    writes: &WriteQueue,
    report: impl FnOnce(Outcome) + Clone + Send + 'static,
) {
    let claimed = match redeem_if_wanted(link, redeem, &pending, ticket, writes) {
        Ok(claimed) => claimed,
        Err(problem) => {
            report(Outcome {
                spent: false,
                result: Err(problem),
            });
            return;
        }
    };
    let (queued_report, saving) = (report.clone(), ticket.clone());
    let queued = writes.write("worker-claim-save", move || {
        queued_report(Outcome {
            spent: true,
            result: saving.save_if_newest(|| save_claim(&claimed)),
        });
    });
    if let Err(e) = queued {
        report(Outcome {
            spent: true,
            result: Err(format!(
                "The connection could not be saved: {e}. The code is used up; make a new one."
            )),
        });
    }
    // Queued (or refused): the quit need not wait any longer.
    drop(pending);
}

/// Saves a redeemed code's connection and certificate. What the save replaces is read in the
/// same step as the save.
fn save_claim(claimed: &Claim) -> Result<(), String> {
    commit_claim(
        || {
            let mut earlier = (claimed.addresses.clone(), claimed.name.clone());
            settings::update(|s| {
                std::mem::swap(&mut s.worker_coordinator, &mut earlier.0);
                std::mem::swap(&mut s.worker_coordinator_name, &mut earlier.1);
            })
            .map(|()| earlier)
        },
        || claimed.write_certificate(),
        |(addresses, name)| {
            // Best effort: the settings write already failed once or the folder is full.
            let _ = settings::update(|s| {
                s.worker_coordinator = addresses;
                s.worker_coordinator_name = name;
            });
        },
    )
}

/// Commits a claim in the order that cannot leave a new certificate with an old connection:
/// the connection is saved first (`save` returns what it replaced), then the certificate is
/// written (`write`); when that fails the earlier connection is put back with `restore`.
///
/// # Errors
///
/// The plain-words reason of the step that failed; nothing is changed then.
pub(super) fn commit_claim<P>(
    save: impl FnOnce() -> Result<P, String>,
    write: impl FnOnce() -> Result<(), String>,
    restore: impl FnOnce(P),
) -> Result<(), String> {
    let previous = save().map_err(|e| {
        format!("The connection could not be saved: {e} The code is used up; make a new one.")
    })?;
    if let Err(e) = write() {
        restore(previous);
        return Err(format!(
            "{e} The earlier connection was kept. The code is used up; make a new one."
        ));
    }
    Ok(())
}

/// Refuses a folder that already holds a certificate for another purpose, so claiming never
/// overwrites a viewer certificate. A folder with no certificate, or a worker one, is fine.
pub(super) fn folder_conflict(folder: &Path) -> Option<String> {
    foreign_certificate(join::bundle_role(folder).ok())
}

fn foreign_certificate(role: Option<PeerRole>) -> Option<String> {
    match role {
        Some(PeerRole::Viewer | PeerRole::Monitor | PeerRole::Admin) => Some(
            "That folder already holds a certificate for another purpose. Choose another folder."
                .to_owned(),
        ),
        Some(PeerRole::Worker) | None => None,
    }
}

/// What the page wants done with this computer's coordinator while the join runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LocalWish {
    /// Nothing.
    None,
    /// Stop it: a join and a coordinator do not run side by side.
    Stop,
    /// Start it: the join ended and this computer runs a coordinator again.
    Start,
    /// Start it once it has stopped: a join that was given up had asked it to stop, and the
    /// shell may not show that yet.
    StartWhenStopped,
}

/// One look at the shell: whether to press its Start/Stop button now, and what is still wished.
/// While the coordinator is starting or stopping (`busy`) the wish waits; a wish whose goal is
/// reached is dropped.
pub(super) const fn local_step(wish: LocalWish, running: bool, busy: bool) -> (bool, LocalWish) {
    match wish {
        LocalWish::None => (false, LocalWish::None),
        _ if busy => (false, wish),
        LocalWish::Stop => (running, LocalWish::None),
        LocalWish::Start => (!running, LocalWish::None),
        LocalWish::StartWhenStopped if running => (false, wish),
        LocalWish::StartWhenStopped => (true, LocalWish::None),
    }
}

/// Whether a join that waits for this computer's coordinator to stop may start now: only when
/// nothing is wished any more (`rest`; a Stop pressed on this very look leaves the wish
/// dropped, so the caller passes `waiting` as false then) and the coordinator neither runs nor
/// is on its way (`running`, `busy`). A join starts beside a running coordinator never.
pub(super) const fn join_may_start(
    waiting: bool,
    rest: LocalWish,
    running: bool,
    busy: bool,
) -> bool {
    waiting && matches!(rest, LocalWish::None) && !running && !busy
}

/// What the page does about a stop it asked for, at one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StopStep {
    /// No stop is going on.
    NotStopping,
    /// The join has not ended yet: show "Stopping…" and allow no new start.
    Wait,
    /// The join has ended: let go of it and start the coordinator of this computer.
    Done,
}

/// The one rule of a stop: it is over only when the join itself has ended, not when it was asked.
pub(super) const fn stop_step(stopping: bool, finished: bool) -> StopStep {
    match (stopping, finished) {
        (false, _) => StopStep::NotStopping,
        (true, false) => StopStep::Wait,
        (true, true) => StopStep::Done,
    }
}

/// Why the certificate folder cannot be changed right now, or `None` when it can: a join (or its
/// stop, or a claim) uses the folder it started with, so a folder picked meanwhile would be
/// saved while the join runs with the old one and the next start would find no certificate.
pub(super) const fn folder_change_refusal(join_active: bool, busy: bool) -> Option<&'static str> {
    if join_active || busy {
        Some("Stop the connection first, then choose another certificate folder.")
    } else {
        None
    }
}

/// Reads the pasted text.
pub(super) fn check_link(text: &str) -> LinkCheck {
    if text.trim().is_empty() {
        return LinkCheck::Empty;
    }
    match PairingLink::parse(text) {
        Ok(link) => match link.role {
            PeerRole::Worker => LinkCheck::Worker(Box::new(link)),
            PeerRole::Viewer => LinkCheck::Problem(VIEWER_LINK.to_owned()),
            PeerRole::Monitor | PeerRole::Admin => LinkCheck::Problem(MANAGER_LINK.to_owned()),
        },
        Err(e) => LinkCheck::Problem(e.to_string()),
    }
}

/// "Garage coordinator · 192.168.178.40:7880": who the link is for and where.
pub(super) fn coordinator_label(link: &PairingLink) -> String {
    let name = link.name.trim();
    let name = if name.is_empty() {
        "Another coordinator"
    } else {
        name
    };
    link.addrs
        .first()
        .map_or_else(|| name.to_owned(), |addr| format!("{name} \u{b7} {addr}"))
}

/// The name the status lines use.
pub(super) fn coordinator_name(settings: &CoordinatorSettings) -> String {
    let name = settings.worker_coordinator_name.trim();
    if name.is_empty() {
        "the coordinator".to_owned()
    } else {
        name.to_owned()
    }
}

/// The saved connection as a line, or empty when none is saved or its certificate is gone.
pub(super) fn saved_text(settings: &CoordinatorSettings, folder: &Path) -> String {
    let Some(first) = settings.worker_coordinator.first() else {
        return String::new();
    };
    if join::bundle_problem(folder).is_some() {
        return String::new();
    }
    let name = settings.worker_coordinator_name.trim();
    if name.is_empty() {
        first.clone()
    } else {
        format!("{name} \u{b7} {first}")
    }
}

/// The certificate folder: the chosen one, or `worker-cert` in the per-user data folder.
pub(super) fn cert_dir_for(settings: &CoordinatorSettings) -> PathBuf {
    if let Some(chosen) = &settings.worker_cert_dir {
        return chosen.clone();
    }
    settings::default_data_dir()
        .or_else(|| local::folder().map(|f| f.data_dir().to_path_buf()))
        .unwrap_or_default()
        .join("worker-cert")
}

/// The `join` arguments the saved choices mean.
pub(super) fn join_args(settings: &CoordinatorSettings, cert_dir: PathBuf) -> JoinArgs {
    JoinArgs {
        coordinator: settings.worker_coordinator.join(","),
        cert_dir,
        slots: usize::try_from(settings.worker_slots).unwrap_or(2).max(1),
        threads: usize::try_from(settings.worker_threads).unwrap_or(0),
        compute_mode: compute_mode(settings.worker_mode),
        token: None,
        enroll_addr: None,
        payload_encoding: PayloadChoice::Auto,
    }
}

/// "GPU only" needs a build with the GPU renderer; without it the work stays hybrid.
const fn compute_mode(choice: RenderChoice) -> ComputeMode {
    match choice {
        RenderChoice::Gpu if cfg!(feature = "gpu") => ComputeMode::OnlyGpu,
        RenderChoice::Cpu => ComputeMode::OnlyCpu,
        RenderChoice::GpuAndCpu | RenderChoice::Gpu => ComputeMode::Hybrid,
    }
}

/// "Radeon 780M · 16 threads" (or just the threads when the graphics card is unknown).
pub(super) fn hardware_text(hardware: &str, threads: i32) -> String {
    let threads = format!("{threads} threads");
    if hardware.trim().is_empty() {
        format!("{threads} on this computer")
    } else {
        format!("{} \u{b7} {threads}", hardware.trim())
    }
}

/// The page's phase code: 1 connecting, 2 joined and waiting, 3 rendering, 4 reconnecting.
pub(super) const fn phase_code(phase: join::JoinPhase) -> i32 {
    match phase {
        join::JoinPhase::Connecting => 1,
        join::JoinPhase::Joined => 2,
        join::JoinPhase::Rendering => 3,
        join::JoinPhase::Reconnecting => 4,
        join::JoinPhase::Stopped => 0,
    }
}

/// The headline of the status card.
pub(super) fn status_text(phase: join::JoinPhase, name: &str) -> String {
    match phase {
        join::JoinPhase::Connecting => format!("Connecting to {name}\u{2026}"),
        join::JoinPhase::Joined => format!("Connected \u{b7} waiting for work from {name}"),
        join::JoinPhase::Rendering => format!("Connected \u{b7} rendering for {name}"),
        join::JoinPhase::Reconnecting => format!("Waiting for {name} \u{b7} trying again"),
        join::JoinPhase::Stopped => String::new(),
    }
}

/// "for 18 min" while joined, otherwise empty.
pub(super) fn status_right(status: &JoinStatus) -> String {
    status
        .joined_for
        .map_or_default(|joined| format!("for {}", uptime_text(joined.as_secs())))
}

/// One slot's chip: "slot 1: rendering".
pub(super) fn chip_text(index: usize, phase: SlotPhase) -> String {
    let word = match phase {
        SlotPhase::Connecting => "connecting",
        SlotPhase::Idle => "waiting",
        SlotPhase::Rendering => "rendering",
        SlotPhase::Reconnecting => "reconnecting",
    };
    format!("slot {}: {word}", index + 1)
}

#[cfg(test)]
mod tests {
    mod certificate;

    use super::*;
    use crate::{
        gui::util::{claims::Claims, write_queue::Latest},
        test_support::TempDir,
    };
    use join::JoinPhase;
    use std::{
        cell::{Cell, RefCell},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    fn link_text(role: PeerRole) -> String {
        PairingLink::new(
            role,
            "Garage coordinator",
            vec!["192.168.178.40:7880".parse().expect("address")],
            7881,
            "GW1-TESTTOKEN123",
        )
        .build()
        .expect("link")
    }

    #[test]
    fn a_worker_link_is_accepted_and_names_its_coordinator() {
        let LinkCheck::Worker(link) = check_link(&link_text(PeerRole::Worker)) else {
            panic!("a worker link must be accepted");
        };
        assert_eq!(
            coordinator_label(&link),
            "Garage coordinator \u{b7} 192.168.178.40:7880"
        );
    }

    #[test]
    fn a_viewer_link_says_where_to_get_the_right_one() {
        let LinkCheck::Problem(text) = check_link(&link_text(PeerRole::Viewer)) else {
            panic!("a viewer link is not for lending render power");
        };
        assert_eq!(
            text,
            "This code is for a phone or a viewer. On the coordinator, choose Add a render computer."
        );
        assert!(matches!(
            check_link(&link_text(PeerRole::Admin)),
            LinkCheck::Problem(_)
        ));
    }

    #[test]
    fn nothing_and_nonsense_are_told_apart_and_leak_nothing() {
        assert!(matches!(check_link("   "), LinkCheck::Empty));
        let LinkCheck::Problem(text) = check_link("https://example.com/GW1-SECRET") else {
            panic!("not a pairing link");
        };
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn the_modes_round_trip_and_the_gpu_choice_needs_the_gpu_build() {
        // The worker page uses the Render computers page's own index functions.
        for choice in [
            RenderChoice::GpuAndCpu,
            RenderChoice::Gpu,
            RenderChoice::Cpu,
        ] {
            let index = crate::gui::pages::render_rows::mode_index(choice.into());
            let back = crate::gui::pages::render_rows::mode_from_index(index);
            assert_eq!(RenderChoice::from(back), choice);
        }
        assert_eq!(
            RenderChoice::from(crate::gui::pages::render_rows::mode_from_index(9)),
            RenderChoice::GpuAndCpu
        );
        assert_eq!(compute_mode(RenderChoice::Cpu), ComputeMode::OnlyCpu);
        assert_eq!(compute_mode(RenderChoice::GpuAndCpu), ComputeMode::Hybrid);
        let gpu = compute_mode(RenderChoice::Gpu);
        assert_eq!(
            gpu,
            if cfg!(feature = "gpu") {
                ComputeMode::OnlyGpu
            } else {
                ComputeMode::Hybrid
            }
        );
    }

    #[test]
    fn the_saved_choices_become_the_join_arguments() {
        let settings = CoordinatorSettings {
            worker_coordinator: vec!["10.0.0.5:7880".to_owned(), "192.168.1.5:7880".to_owned()],
            worker_slots: 3,
            worker_threads: 6,
            worker_mode: RenderChoice::Cpu,
            ..CoordinatorSettings::default()
        };
        let args = join_args(&settings, PathBuf::from("certs"));
        assert_eq!(args.coordinator, "10.0.0.5:7880,192.168.1.5:7880");
        assert_eq!((args.slots, args.threads), (3, 6));
        assert_eq!(args.compute_mode, ComputeMode::OnlyCpu);
        assert!(args.token.is_none() && args.enroll_addr.is_none());
        assert_eq!(args.cert_dir, PathBuf::from("certs"));
    }

    #[test]
    fn the_status_reads_in_plain_words() {
        assert_eq!(
            status_text(JoinPhase::Rendering, "Garage coordinator"),
            "Connected \u{b7} rendering for Garage coordinator"
        );
        assert_eq!(
            status_text(JoinPhase::Joined, "the coordinator"),
            "Connected \u{b7} waiting for work from the coordinator"
        );
        assert_eq!(chip_text(0, SlotPhase::Rendering), "slot 1: rendering");
        assert_eq!(chip_text(1, SlotPhase::Idle), "slot 2: waiting");
        assert_eq!(
            hardware_text("Radeon 780M", 16),
            "Radeon 780M \u{b7} 16 threads"
        );
        assert_eq!(hardware_text("", 8), "8 threads on this computer");
        assert_eq!(phase_code(JoinPhase::Reconnecting), 4);
    }

    #[test]
    fn a_missing_certificate_hides_the_saved_connection() {
        let settings = CoordinatorSettings {
            worker_coordinator: vec!["10.0.0.5:7880".to_owned()],
            worker_coordinator_name: "Garage coordinator".to_owned(),
            ..CoordinatorSettings::default()
        };
        let dir = TempDir::new("worker-mode");
        let missing = dir.join("no-such-folder");
        assert_eq!(saved_text(&settings, &missing), "");
        assert_eq!(coordinator_name(&settings), "Garage coordinator".to_owned());
        assert_eq!(
            coordinator_name(&CoordinatorSettings::default()),
            "the coordinator"
        );
    }

    /// A settings write that fails stops the claim before the certificate changes, so
    /// the new certificate never meets the old connection.
    #[test]
    fn a_failed_save_writes_no_certificate() {
        let written = Cell::new(false);
        let result = commit_claim(
            || Err::<(), _>("The disk is full.".to_owned()),
            || {
                written.set(true);
                Ok(())
            },
            |()| (),
        );
        let reason = result.expect_err("the save failed");
        assert!(reason.contains("The disk is full."), "{reason}");
        assert!(reason.contains("make a new one"), "{reason}");
        assert!(
            !written.get(),
            "the certificate was written after a failed save"
        );
    }

    /// A certificate that cannot be written puts the earlier connection back.
    #[test]
    fn a_failed_certificate_write_restores_the_earlier_connection() {
        let restored = RefCell::new(None);
        let result = commit_claim(
            || Ok("the earlier connection".to_owned()),
            || Err("The disk is full.".to_owned()),
            |previous| *restored.borrow_mut() = Some(previous),
        );
        assert!(result.is_err());
        assert_eq!(restored.borrow().as_deref(), Some("the earlier connection"));
        let kept = RefCell::new(false);
        assert_eq!(
            commit_claim(|| Ok(()), || Ok(()), |()| *kept.borrow_mut() = true),
            Ok(())
        );
        assert!(!*kept.borrow(), "a good claim restores nothing");
    }

    /// A stop is over only when the join has ended; asking is not enough, so a quick
    /// Start never runs a second join beside the old one.
    #[test]
    fn a_stop_waits_for_the_join_to_end() {
        assert_eq!(stop_step(false, true), StopStep::NotStopping);
        assert_eq!(stop_step(false, false), StopStep::NotStopping);
        assert_eq!(stop_step(true, false), StopStep::Wait);
        assert_eq!(stop_step(true, true), StopStep::Done);
    }

    /// A join waits until the coordinator of this computer has stopped: not while it
    /// runs, not while it is stopping, and the wish to stop it is carried out.
    #[test]
    fn a_join_starts_only_after_the_coordinator_has_stopped() {
        let none = LocalWish::None;
        assert!(join_may_start(true, none, false, false));
        assert!(!join_may_start(true, none, true, false), "it runs");
        assert!(!join_may_start(true, none, false, true), "it is busy");
        assert!(!join_may_start(true, LocalWish::Stop, false, false));
        assert!(!join_may_start(false, none, false, false), "no join waits");
    }

    /// A certificate folder picked while a join runs, is stopping or is being claimed
    /// is refused with words; an idle page takes it.
    #[test]
    fn a_folder_cannot_change_under_a_join() {
        assert!(folder_change_refusal(true, false).is_some());
        assert!(folder_change_refusal(false, true).is_some());
        assert!(folder_change_refusal(true, true).is_some());
        assert_eq!(folder_change_refusal(false, false), None);
    }

    /// A connection stops the coordinator once it is not busy, and a stop starts it.
    #[test]
    fn the_coordinator_follows_the_join() {
        // Connect: stop a running coordinator, wait while it is busy, leave a stopped one.
        assert_eq!(
            local_step(LocalWish::Stop, true, false),
            (true, LocalWish::None)
        );
        assert_eq!(
            local_step(LocalWish::Stop, true, true),
            (false, LocalWish::Stop)
        );
        assert_eq!(
            local_step(LocalWish::Stop, false, false),
            (false, LocalWish::None)
        );
        // Stop: start a stopped coordinator, wait while it stops, leave a running one.
        assert_eq!(
            local_step(LocalWish::Start, false, false),
            (true, LocalWish::None)
        );
        assert_eq!(
            local_step(LocalWish::Start, false, true),
            (false, LocalWish::Start)
        );
        assert_eq!(
            local_step(LocalWish::Start, true, false),
            (false, LocalWish::None)
        );
        assert_eq!(
            local_step(LocalWish::None, true, false),
            (false, LocalWish::None)
        );
        // A join given up after it asked for the stop: the start waits until the shell
        // shows the coordinator stopped.
        assert_eq!(
            local_step(LocalWish::StartWhenStopped, true, false),
            (false, LocalWish::StartWhenStopped)
        );
        assert_eq!(
            local_step(LocalWish::StartWhenStopped, false, false),
            (true, LocalWish::None)
        );
    }

    /// A claim that has not redeemed when the quit begins, or that was given up, redeems
    /// nothing. Fails when the address attempts start all the same.
    #[test]
    fn no_code_is_redeemed_once_the_claim_is_not_wanted() {
        let dir = TempDir::new("claim-not-wanted");
        let _store = settings::init_for_test(dir.join("coordinator.toml"));
        let folder = dir.join("cert");
        settings::update(|s| s.worker_cert_dir = Some(folder)).expect("the folder is saved");
        let LinkCheck::Worker(link) = check_link(&link_text(PeerRole::Worker)) else {
            panic!("a worker link must be accepted");
        };
        let asked = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&asked);
        let redeem: Claimer = Arc::new(move |_, _| {
            seen.store(true, Ordering::SeqCst);
            Err("asked".to_owned())
        });
        let writes = WriteQueue::new("claim-test");
        let preparation = Latest::default();
        for quitting in [true, false] {
            let claims = Claims::new();
            claims.set_close_wait(Duration::ZERO);
            let pending = claims.begin().expect("open");
            if quitting {
                let _ = claims.close();
            }
            let (report, outcomes) = mpsc::channel();
            let newest = Arc::default();
            let ticket = Ticket::new(preparation.take(), preparation.clone(), newest);
            if !quitting {
                let _given_up = preparation.take();
            }
            claim_and_commit(&link, &redeem, pending, &ticket, &writes, move |outcome| {
                let _ = report.send((outcome.spent, outcome.result.is_err()));
            });
            assert_eq!(outcomes.try_recv(), Ok((false, true)), "quit {quitting}");
            assert!(!asked.load(Ordering::SeqCst), "quit {quitting}: redeemed");
        }
    }
}
