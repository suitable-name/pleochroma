//! Remote setup commands use a separate worker and reject replaced connection results.
//!
//! Forget Server also lives here: a confirmation dialog (id [`DIALOG_FORGET`], answered
//! in [`handle_dialog_result`]), then the worker erases the stored credentials and the UI
//! thread clears the saved server and leaves the Remote render backend.
//!
//! Pairing by link lives here too. The Android deep link `pleochroma://pair?...` reaches
//! Rust through the JNI native `MainActivity.nativePairingLink` (defined at the bottom of
//! this file, Android only), which calls [`receive_pairing_link`] from any thread; the
//! "Paste pairing link" field calls the same path. A link never connects by itself: it
//! opens the confirm sheet ("Pair with <name>?", plus "This replaces <name>" when the phone
//! is already paired), and only the Pair button starts [`remote::pair`].
//!
//! The "Scan QR code" button opens the Kotlin `ScannerActivity` ([`bridge::start_qr_scan`]);
//! a scanned code comes back through the same `nativePairingLink` as a deep link, so it also
//! ends in the confirm sheet. Finding the computer again lives here too: when a connection
//! test, a remote render, an export or a jobs request reaches none of the saved addresses
//! ([`connect_failed`]), [`begin_rediscovery`] browses the local network (Kotlin
//! `NsdDiscovery`), and an announcement of the paired CA is connected to with the saved
//! credentials before its addresses replace the saved ones
//! ([`pleochroma_mobile_core::remote_discovery`]). A browse ends by itself, and Kotlin
//! tells Rust when it does ([`rediscovery_ended`]), so the next failure starts a new one. A
//! remote render that failed on the old address starts over once the computer is found.

mod connection;
mod local_network;
mod pairing;
mod rediscovery;

use crate::{AppWindow, JobRow, RemoteModel, Shell, push::toast};
use pleochroma_mobile_core::{
    app_state::AppState,
    remote::{self, PairingOffer},
    settings::{RemoteTransfer, RenderBackend},
    tasks::BackgroundQueue,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};
use zeroize::Zeroizing;

use connection::{save, start};
#[cfg(target_os = "android")]
use local_network::local_network_answered;
pub use local_network::{
    local_network_for_background, local_network_granted, local_network_retry, with_local_network,
};
use pairing::{begin_pairing, dismiss_pairing, show_pair_error, wire_pairing};
#[cfg(doc)]
use rediscovery::begin_rediscovery;
pub use rediscovery::connect_failed;
#[cfg(all(doc, not(target_os = "android")))]
use rediscovery::rediscovery_ended;
#[cfg(target_os = "android")]
use rediscovery::{rediscovery_ended, service_found};
use rediscovery::stop_rediscovery;

/// A pairing link waiting for the window, and the window to hand it to. The deep link can
/// arrive on a JNI thread, or before the window exists (a cold start from a link).
struct Inbox {
    pending: Option<Zeroizing<String>>,
    window: Option<slint::Weak<AppWindow>>,
}
static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
    pending: None,
    window: None,
});

fn inbox() -> MutexGuard<'static, Inbox> {
    INBOX.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hands a pairing link to the app, from any thread. The text is a secret: it is wiped once
/// read and never logged. The confirm sheet opens on the UI thread; a link that arrives
/// before the Remote page is wired waits for [`wire`].
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn receive_pairing_link(text: &str) {
    let window = {
        let mut inbox = inbox();
        inbox.pending = Some(Zeroizing::new(text.to_owned()));
        inbox.window.clone()
    };
    if let Some(window) = window {
        let _queued = window.upgrade_in_event_loop(|window| take_pending_link(&window));
    }
}

/// Opens the sheet for the link waiting in the inbox, if any (on the UI thread).
fn take_pending_link(window: &AppWindow) {
    let pending = inbox().pending.take();
    if let Some(text) = pending {
        begin_pairing(window, &text);
    }
}

/// The dialog id of "Forget Server?" (ids 4000-4099 belong to this page; `design::wire`
/// routes the answer to [`handle_dialog_result`]).
pub const DIALOG_FORGET: i32 = 4001;
/// The dialog after a new pairing that asks whether to render on that computer; answered
/// in [`handle_dialog_result`] (inside the Remote range 4000..=4099 of `design::dialog_owner`).
pub const DIALOG_RENDER_REMOTE: i32 = 4002;
/// The dialog after a new pairing that asks whether to copy the computer's designs to this
/// phone (a sync). It comes after the render question and the connection test; answered in
/// [`handle_dialog_result`] (inside the Remote range 4000..=4099 of `design::dialog_owner`).
pub const DIALOG_LIBRARY_SYNC: i32 = 4003;

/// The question the dialog asks. It names what is deleted, that it cannot be undone and
/// what stays on the server (the phone cannot revoke its own certificate there).
const FORGET_BODY: &str = concat!(
    "This deletes the pairing credentials on this phone, including the Android Keystore ",
    "key that protects them, and clears the saved server name and address. It cannot be ",
    "undone: to use the server again you must pair this phone with a new pairing code. ",
    "If Remote rendering is selected, it switches back to Automatic. The server keeps its ",
    "own list of paired phones and any server jobs until its operator removes them.",
);

/// What a new pairing still waits for before it may offer to copy the computer's designs:
/// the answer to "Render on <name>?" (when that was asked) and the connection test, which
/// says whether the computer shares a library at all.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PostPair {
    /// The computer's name for the offer.
    name: String,
    /// "Render on <name>?" is on screen and not answered yet.
    render_pending: bool,
    /// What the connection test learned: `None` until it has finished.
    library: Option<bool>,
}

impl PostPair {
    /// A pairing that just installed; `render_asked` is whether 4002 was shown.
    fn new(name: &str, render_asked: bool) -> Self {
        Self {
            name: name.to_owned(),
            render_pending: render_asked,
            library: None,
        }
    }

    /// Whether the offer may show now: the render question is answered and the test found a
    /// library on the computer. A computer that only renders, or a test that failed (which
    /// drops the whole record), never gets the offer.
    const fn should_offer(&self) -> bool {
        !self.render_pending && matches!(self.library, Some(true))
    }
}

struct Runtime {
    window: slint::Weak<AppWindow>,
    state: Rc<RefCell<AppState>>,
    queue: BackgroundQueue,
    next: u64,
    active: Option<(u64, Arc<AtomicBool>)>,
    installing: bool,
    /// The worker is erasing the stored credentials; setup requests wait for it.
    forgetting: bool,
    /// The pairing link the confirm sheet is asking about; taken when the user confirms.
    offer: Option<PairingOffer>,
    /// A pairing is claiming its certificate on the worker (the sheet shows "Pairing...").
    pairing: bool,
    /// The computer a pairing just installed: the next connection test says "Connected to
    /// <name>." instead of the technical summary.
    announce: Option<String>,
    /// What the offer to copy the computer's designs waits for; set by a new pairing.
    post_pair: Option<PostPair>,
}
thread_local! { static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) }; }
thread_local! {
    // A saved address alone does not establish an authenticated render connection.
    static RENDER_CONNECTION: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Whether this endpoint passed a render-capable handshake or delivered a render frame.
pub fn render_connected(app: &AppState) -> bool {
    app.settings.remote.enrolled
        && RENDER_CONNECTION
            .with(|value| value.borrow().as_deref() == Some(app.settings.remote.address.trim()))
}

/// Records connection evidence for the current endpoint, never across app restarts.
pub fn record_render_connection(app: &AppState, connected: bool) {
    RENDER_CONNECTION.with(|value| {
        *value.borrow_mut() = connected.then(|| app.settings.remote.address.trim().to_owned());
    });
}

pub fn wire(window: &AppWindow, state: &Rc<RefCell<AppState>>) {
    RUNTIME.with(|value| {
        *value.borrow_mut() = Some(Runtime {
            window: window.as_weak(),
            state: Rc::clone(state),
            queue: BackgroundQueue::new("remote-setup"),
            next: 0,
            active: None,
            installing: false,
            forgetting: false,
            offer: None,
            pairing: false,
            announce: None,
            post_pair: None,
        });
    });
    inbox().window = Some(window.as_weak());
    let model = window.global::<RemoteModel>();
    let app = state.borrow();
    model.set_name(app.settings.remote.name.as_str().into());
    model.set_address(app.settings.remote.address.as_str().into());
    model.set_paired(app.settings.remote.enrolled);
    model.set_transfer(i32::from(
        app.settings.remote.transfer == RemoteTransfer::FullData,
    ));
    model.set_cadence(i32::try_from(app.settings.remote.cadence_ms).unwrap_or(500));
    model.set_allow_metered(app.settings.remote.allow_metered);
    drop(app);
    crate::remote_jobs::wire(window, state);
    let weak = window.as_weak();
    model.on_save(move || {
        if let Some(window) = weak.upgrade() {
            save(&window);
        }
    });
    let weak = window.as_weak();
    model.on_enroll(move || {
        if let Some(window) = weak.upgrade() {
            with_local_network(&window, |window| start(window, true));
        }
    });
    let weak = window.as_weak();
    model.on_test(move || {
        if let Some(window) = weak.upgrade() {
            with_local_network(&window, |window| start(window, false));
        }
    });
    let weak = window.as_weak();
    model.on_cancel(move || {
        interrupt();
        if let Some(window) = weak.upgrade() {
            window.global::<RemoteModel>().set_token("".into());
        }
    });
    let weak = window.as_weak();
    model.on_hidden(move || {
        if let Some(window) = weak.upgrade() {
            dismiss_pairing(&window);
        }
        interrupt();
        if let Some(window) = weak.upgrade() {
            let model = window.global::<RemoteModel>();
            model.set_token("".into());
            model.set_link_text("".into());
        }
    });
    let weak = window.as_weak();
    model.on_close(move || {
        if let Some(window) = weak.upgrade() {
            // Back closes the confirm sheet first and leaves the page on the next press.
            if window.global::<RemoteModel>().get_pair_open() && dismiss_pairing(&window) {
                return;
            }
        }
        interrupt();
        if let Some(window) = weak.upgrade() {
            let model = window.global::<RemoteModel>();
            model.set_token("".into());
            model.set_link_text("".into());
            window.global::<Shell>().set_more_page(0);
        }
    });
    wire_pairing(window);
    let weak = window.as_weak();
    model.on_forget_server(move || {
        if let Some(window) = weak.upgrade() {
            ask_forget(&window);
        }
    });
    // A link that started the app arrived before this page existed; open its sheet once the
    // event loop runs, so the start-up code cannot move the page away afterwards.
    let weak = window.as_weak();
    let _queued = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            take_pending_link(&window);
        }
    });
}

/// Answers this page's dialog (Forget Server). Returns false for any other dialog id.
pub fn handle_dialog_result(window: &AppWindow, id: i32, confirmed: bool) -> bool {
    match id {
        DIALOG_FORGET => {
            if confirmed {
                start_forget(window);
            }
            true
        }
        DIALOG_RENDER_REMOTE => {
            if confirmed {
                // The render page's own backend picker: it saves the settings, stops the
                // running render and refreshes the page.
                window
                    .global::<crate::RenderModel>()
                    .invoke_backend_selected(RenderBackend::Remote.index());
            }
            // The render question is settled: the library offer may follow (once the
            // connection test has said whether the computer shares one).
            RUNTIME.with(|value| {
                if let Some(runtime) = value.borrow_mut().as_mut()
                    && let Some(post) = runtime.post_pair.as_mut()
                {
                    post.render_pending = false;
                }
            });
            queue_library_known(window);
            true
        }
        DIALOG_LIBRARY_SYNC => {
            if confirmed {
                crate::library::start_sync(window, crate::library::SyncStart::AfterPairing);
            } else {
                toast::show(window, "You can sync any time from the Library page.");
            }
            true
        }
        _ => false,
    }
}

/// Whether a new pairing asks to render on the computer: not when the render backend is
/// already Remote (`already_remote`, as [`remote::remember_paired`] reports it).
const fn should_ask_render_remote(already_remote: bool) -> bool {
    !already_remote
}

/// Asks after a new pairing whether the picture should be rendered on that computer. Only
/// the answer in [`handle_dialog_result`] changes the render settings.
fn ask_render_remote(window: &AppWindow, name: &str) {
    let name = if name.trim().is_empty() {
        "this computer"
    } else {
        name.trim()
    };
    window.global::<Shell>().invoke_show_dialog(
        DIALOG_RENDER_REMOTE,
        format!("Render on {name}?").into(),
        concat!(
            "The computer renders the pictures and this phone sends it the design. ",
            "You can change this later in the render settings."
        )
        .into(),
        format!("Use {name}").into(),
        "Keep on this phone".into(),
    );
}

/// What the offer to copy the computer's designs says: the title and the body. A computer
/// without a name is "this computer".
fn library_offer_texts(name: &str) -> (String, String) {
    let name = name.trim();
    let (title_name, lead) = if name.is_empty() {
        ("this computer", "This computer")
    } else {
        (name, name)
    };
    (
        format!("Copy designs from {title_name}?"),
        format!(
            concat!(
                "{} shares a design library. Copy its designs to this phone to search and ",
                "open them without a connection. The first copy can take a few minutes and ",
                "uses storage on this phone. Later, tap Sync on the Library page to fetch ",
                "only what changed.",
            ),
            lead
        ),
    )
}

/// Asks after a new pairing whether to copy the computer's designs to this phone. Only the
/// answer in [`handle_dialog_result`] starts a sync.
fn ask_library_sync(window: &AppWindow, name: &str) {
    let (title, body) = library_offer_texts(name);
    window.global::<Shell>().invoke_show_dialog(
        DIALOG_LIBRARY_SYNC,
        title.into(),
        body.into(),
        "Copy Designs".into(),
        "Not Now".into(),
    );
}

/// Queues [`library_known`]: the code that calls this may still hold the runtime, and the
/// dialog that was just answered must be closed before another one opens.
fn queue_library_known(window: &AppWindow) {
    let weak = window.as_weak();
    let _queued = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            library_known(&window);
        }
    });
}

/// Something about the computer's library changed (the test said whether it shares one, or
/// the render question was answered): the Library page reads the saved answer, and the
/// offer to copy the designs shows when everything it waits for is in.
fn library_known(window: &AppWindow) {
    let state = RUNTIME.with(|value| {
        value
            .borrow()
            .as_ref()
            .map(|runtime| Rc::clone(&runtime.state))
    });
    if let Some(state) = state {
        crate::design::refresh(window, &state);
    }
    offer_after_pairing(window);
}

/// Shows the offer to copy the computer's designs once, when a new pairing waits for
/// nothing more. Another dialog on screen keeps it from showing.
fn offer_after_pairing(window: &AppWindow) {
    if window.global::<Shell>().get_dialog_visible() {
        return;
    }
    let name = RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let runtime = guard.as_mut()?;
        let name = runtime
            .post_pair
            .as_ref()
            .filter(|post| post.should_offer())?
            .name
            .clone();
        runtime.post_pair = None;
        Some(name)
    });
    if let Some(name) = name {
        ask_library_sync(window, &name);
    }
}

/// Asks before the pairing credentials are deleted. The answer arrives in
/// [`handle_dialog_result`].
fn ask_forget(window: &AppWindow) {
    window.global::<Shell>().invoke_show_dialog(
        DIALOG_FORGET,
        "Forget Server?".into(),
        FORGET_BODY.into(),
        "Forget Server".into(),
        "Cancel".into(),
    );
}

/// Starts erasing the credentials once the user confirmed (on the UI thread). Nothing in
/// the settings changes until the worker reports success, so a failure can be retried.
fn start_forget(window: &AppWindow) {
    let model = window.global::<RemoteModel>();
    let Some(busy) = RUNTIME.with(|value| {
        value
            .borrow()
            .as_ref()
            .map(|runtime| runtime.installing || runtime.forgetting)
    }) else {
        return;
    };
    if busy {
        model.set_status(
            "Credentials are being changed. Try Forget Server again in a moment.".into(),
        );
        return;
    }
    // A connection test, a jobs request, or a picture export or Send To Server upload that
    // talks to the server must not hold the credentials while they are erased: each is
    // cancelled and its result dropped. A render on this phone is left alone; a Remote render
    // is stopped by `finish_forget` once the erase succeeds.
    interrupt();
    stop_rediscovery();
    crate::design::render::cancel_remote_export();
    // The computer's library goes with its pairing: a running sync stops first.
    crate::library::remote_changed(window);
    RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let Some(runtime) = guard.as_mut() else {
            return;
        };
        runtime.post_pair = None;
        runtime.forgetting = true;
        model.set_forgetting(true);
        model.set_status("Deleting the stored pairing credentials...".into());
        let platform = Arc::clone(runtime.state.borrow().platform());
        let weak = window.as_weak();
        runtime.queue.submit(move || {
            let result = remote::forget(platform.as_ref());
            let _queued = weak.upgrade_in_event_loop(move |window| finish_forget(&window, result));
        });
    });
}

/// The erase ended (on the UI thread). On success the saved server is cleared, Remote
/// rendering is left and the page is emptied; on failure everything stays as it was.
fn finish_forget(window: &AppWindow, result: Result<(), String>) {
    let model = window.global::<RemoteModel>();
    let state = RUNTIME.with(|value| {
        let mut guard = value.borrow_mut();
        let runtime = guard.as_mut()?;
        runtime.forgetting = false;
        Some(Rc::clone(&runtime.state))
    });
    model.set_forgetting(false);
    let Some(state) = state else {
        return;
    };
    if let Err(error) = result {
        let message = format!("{error} The server is still remembered; try Forget Server again.");
        model.set_status(message.as_str().into());
        toast::show(window, &message);
        return;
    }
    let left_remote = {
        let mut app = state.borrow_mut();
        record_render_connection(&app, false);
        let mut switched = false;
        app.update_settings(|settings| {
            switched = remote::clear_server_settings(settings);
        });
        if switched {
            // The same steps as picking another backend in the Render view.
            app.render.set_user_paused(false);
            app.render.stop();
        }
        switched
    };
    model.set_name("".into());
    model.set_address("".into());
    model.set_paired(false);
    model.set_enrollment_address("".into());
    model.set_token("".into());
    model.set_identity("".into());
    crate::remote_jobs::clear();
    model.set_jobs(ModelRc::new(VecModel::from(Vec::<JobRow>::new())));
    model.set_jobs_status("No server is set up, so there are no server jobs to show.".into());
    model.set_status("Server forgotten. Pair this phone again to use a server.".into());
    crate::design::refresh(window, &state);
    toast::show(
        window,
        if left_remote {
            "Server forgotten. Rendering is back on Automatic."
        } else {
            "Server forgotten."
        },
    );
}

pub fn interrupt() {
    crate::remote_jobs::interrupt();
    let window = RUNTIME.with(|value| {
        if let Some(runtime) = value.borrow_mut().as_mut() {
            if runtime.installing {
                return None;
            }
            if let Some((_, cancel)) = runtime.active.take() {
                cancel.store(true, Ordering::Release);
                // A test that was cancelled must not leave its "Connected to" name behind
                // for the next, unrelated test.
                runtime.announce = None;
                let was_pairing = std::mem::take(&mut runtime.pairing);
                return Some((runtime.window.clone(), was_pairing));
            }
        }
        None
    });
    if let Some((window, was_pairing)) = window
        && let Some(window) = window.upgrade()
    {
        let model = window.global::<RemoteModel>();
        model.set_busy(false);
        model.set_token("".into());
        model.set_status("Connection interrupted. Retry when ready.".into());
        if was_pairing {
            // The code may or may not have been used up before the stop.
            show_pair_error(
                &model,
                "Pairing was interrupted. If it did not finish, show a new code on the computer.",
            );
        }
    }
}
pub fn shutdown() {
    RENDER_CONNECTION.with(|value| *value.borrow_mut() = None);
    interrupt();
    stop_rediscovery();
    crate::remote_jobs::shutdown();
    RUNTIME.with(|value| drop(value.borrow_mut().take()));
    // The window is gone; a link that arrives now waits for the next start.
    inbox().window = None;
}
#[cfg(target_os = "android")]
mod bridge;

/// The desktop preview has no camera scanner and no network browse.
#[cfg(not(target_os = "android"))]
mod bridge {
    /// There is no scanner outside Android.
    pub(super) fn start_qr_scan() -> Result<(), String> {
        Err("Scanning works in the Android app. Paste the pairing link instead.".to_owned())
    }

    /// There is no browse outside Android.
    pub(super) fn start_rediscovery() -> Result<(), String> {
        Err("Finding the computer works in the Android app.".to_owned())
    }

    /// Nothing runs, so nothing stops.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the Android bridge, which can fail"
    )]
    pub(super) const fn stop_rediscovery() -> Result<(), String> {
        Ok(())
    }

    /// The desktop preview asks for nothing: the local network is open.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the same signature as the Android bridge, which can fail"
    )]
    pub(super) const fn ensure_local_network() -> Result<bool, String> {
        Ok(true)
    }
}

/// The deep link's way in from Kotlin. It lives here, not in `platform_android/natives.rs`,
/// so the pairing code stays in one place and needs no change in a file of another lane.
/// The JVM finds it by its mangled name; no registration is needed.
#[cfg(target_os = "android")]
mod deep_link {
    use jni::{
        EnvUnowned,
        errors::{LogErrorAndDefault, Result as JniResult},
        objects::{JObject, JString},
    };

    /// `private external fun nativePairingLink(link: String)` in `MainActivity.kt`.
    ///
    /// The `pleochroma://pair?...` link of an incoming intent. It holds a one-time code, so
    /// nothing here logs it.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativePairingLink<
        'caller,
    >(
        mut unowned: EnvUnowned<'caller>,
        _this: JObject<'caller>,
        link: JString<'caller>,
    ) {
        unowned
            .with_env(|env| -> JniResult<()> {
                // The link holds the one-time code: this copy is wiped when it goes away.
                let text = zeroize::Zeroizing::new(link.try_to_string(env)?);
                super::receive_pairing_link(&text);
                Ok(())
            })
            .resolve::<LogErrorAndDefault>();
    }
}

#[cfg(test)]
mod pairing_render_tests {
    use super::should_ask_render_remote;
    use pleochroma_mobile_core::{
        remote::PairedServer,
        settings::{MobileSettings, RenderBackend},
    };

    #[test]
    fn asks_only_when_the_backend_is_not_already_remote() {
        let mut settings = MobileSettings::default();
        assert_eq!(settings.render.backend, RenderBackend::Automatic);
        let paired = PairedServer {
            name: "Studio".to_owned(),
            addresses: vec!["10.0.0.5:7878".to_owned()],
            enroll_port: 7879,
        };
        let already_remote =
            pleochroma_mobile_core::remote::remember_paired(&mut settings, &paired);
        assert!(should_ask_render_remote(already_remote));
        settings.render.backend = RenderBackend::Remote;
        let already_remote =
            pleochroma_mobile_core::remote::remember_paired(&mut settings, &paired);
        assert!(!should_ask_render_remote(already_remote));
    }
}

#[cfg(test)]
mod post_pair_tests {
    use super::{DIALOG_LIBRARY_SYNC, DIALOG_RENDER_REMOTE, PostPair, library_offer_texts};

    #[test]
    fn the_library_offer_waits_for_the_render_answer_and_the_test() {
        let mut post = PostPair::new("Studio", true);
        assert!(!post.should_offer(), "nothing is known yet");
        post.library = Some(true);
        assert!(
            !post.should_offer(),
            "the test is in but the render question is still open"
        );
        post.render_pending = false;
        assert!(post.should_offer());

        // The other order: the render question is answered before the test finishes.
        let mut post = PostPair::new("Studio", true);
        post.render_pending = false;
        assert!(!post.should_offer(), "the test has not finished");
        post.library = Some(true);
        assert!(post.should_offer());

        // No render question was asked (the backend was already Remote).
        let mut post = PostPair::new("Studio", false);
        assert!(!post.should_offer());
        post.library = Some(true);
        assert!(post.should_offer());
    }

    #[test]
    fn no_offer_for_a_rendering_only_computer() {
        let mut post = PostPair::new("Studio", false);
        post.library = Some(false);
        assert!(!post.should_offer());
        let mut asked = PostPair::new("Studio", true);
        asked.library = Some(false);
        asked.render_pending = false;
        assert!(
            !asked.should_offer(),
            "answering the question changes nothing"
        );
    }

    #[test]
    fn no_offer_when_the_test_failed() {
        // A failed test never fills in `library`; it also drops the record, but even a
        // record that stayed could not offer.
        let mut post = PostPair::new("Studio", false);
        assert_eq!(post.library, None);
        post.render_pending = false;
        assert!(!post.should_offer());
    }

    #[test]
    fn the_offer_is_worded_with_the_computers_name() {
        let (title, body) = library_offer_texts(" Studio PC ");
        assert_eq!(title, "Copy designs from Studio PC?");
        assert!(body.starts_with("Studio PC shares a design library."));
        assert!(body.contains("tap Sync on the Library page"));
        let (title, body) = library_offer_texts("  ");
        assert_eq!(title, "Copy designs from this computer?");
        assert!(body.starts_with("This computer shares a design library."));
    }

    #[test]
    fn the_dialog_ids_sit_in_the_remote_range() {
        for id in [DIALOG_RENDER_REMOTE, DIALOG_LIBRARY_SYNC] {
            assert!((4000..=4099).contains(&id), "dialog {id}");
        }
        assert_eq!(DIALOG_LIBRARY_SYNC, 4003);
    }
}
