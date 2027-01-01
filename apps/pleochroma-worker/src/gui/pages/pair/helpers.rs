//! The pairing dialog's pure helpers: texts, names, addresses and the countdown arithmetic.
//! They read no window and no coordinator, except [`link_addresses_with`], which runs the scan
//! of this computer's adapters it is given and so is only called from a helper thread.

use super::{Failed, phase};
use crate::{
    control::backend::{CoordinatorEvent, CoordinatorState},
    gui::{
        app::{AppWindow, PairState},
        qr,
        util::code_life::{LiveCode, clipboard_line},
    },
};
use pleochroma_net::netinfo::LanAddress;
use slint::{ComponentHandle, Image, SharedString};
use std::time::Duration;

/// The decision behind `window_is_active`: what the operating system window says (`None`: the
/// backend has no such window, as the testing backend) becomes the dialog's "the owner is here".
/// This is what lets an expired code be replaced by itself: a window without an answer counts
/// as active, an inactive one does not.
#[must_use]
pub fn active_from(os_focus: Option<bool>) -> bool {
    os_focus.unwrap_or(true)
}

/// Draws the QR picture of the live code's link. A link that does not fit the largest QR code
/// cannot be used by a phone: the code is cancelled where it was issued, the link is wiped with
/// the [`LiveCode`] (it is consumed here), and the problem to show is returned.
pub fn draw_qr(live: LiveCode) -> Result<(LiveCode, Image), Failed> {
    if let Some(image) = qr::image(live.link()) {
        Ok((live, image))
    } else {
        live.cancel("pair-cancel-code");
        Err(Failed::text(
            "The pairing code is too long to draw. Try again.",
        ))
    }
}

/// Shows why no code could be made, with the one action that helps.
pub fn show_problem(win: &AppWindow, failed: &Failed) {
    let st = win.global::<PairState>();
    st.set_problem_text(SharedString::from(problem_text(
        &failed.state,
        failed.no_network,
        &failed.error,
    )));
    st.set_qr(Image::default());
    st.set_link_shown(SharedString::new());
    st.set_phase(phase::PROBLEM);
}

/// The picture goes and the phase becomes `phase` ("Code expired" or "Code paused").
pub fn stop_showing(win: Option<&AppWindow>, phase: i32) {
    if let Some(win) = win {
        let st = win.global::<PairState>();
        // The sentence "The clipboard was cleared." is true only if a copy was taken back.
        st.set_clipboard_line(SharedString::from(clipboard_line(true, st.get_copied())));
        st.set_qr(Image::default());
        st.set_link_shown(SharedString::new());
        st.set_copied(false);
        st.set_phase(phase);
    }
}

/// The state the coordinator went to when `events` say it is no longer running. The one end of
/// a code that `code_life::verdict` does not decide.
pub fn stopped_by(events: &[CoordinatorEvent]) -> Option<CoordinatorState> {
    events.iter().find_map(|event| match event {
        CoordinatorEvent::StateChanged(state) if !state.is_running() => Some(state.clone()),
        _ => None,
    })
}

/// The line under the countdown: "Code valid for 3 minutes · works once." The minutes are the
/// code's own lifetime rounded up (a remote coordinator may use another than this computer).
#[must_use]
pub fn validity_text(lifetime: Duration) -> String {
    let minutes = lifetime.as_secs().div_ceil(60).max(1);
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!("Code valid for {minutes} {unit} \u{b7} works once.")
}

/// "`word` n" for the lowest n from 1 that is not in `names` (compared without case).
pub fn free_name(word: &str, names: &[&str]) -> String {
    // Among `names.len() + 1` numbered candidates at least one is free.
    (1..=names.len() + 1)
        .map(|n| format!("{word} {n}"))
        .find(|candidate| {
            !names
                .iter()
                .any(|name| name.trim().eq_ignore_ascii_case(candidate))
        })
        .unwrap_or_else(|| word.to_owned())
}

/// The IPv4 addresses a pairing link carries (its `a=` parts), without ports.
pub fn link_ips(link: &str) -> Vec<String> {
    link.split('&')
        .filter_map(|part| part.strip_prefix("a="))
        .map(|addr| addr.rsplit_once(':').map_or(addr, |(ip, _)| ip).to_string())
        .collect()
}

/// The addresses of a link as chip texts: "192.168.178.20 · Wi-Fi" when the adapter is known.
/// Adapter names are only known for this computer's own coordinator (`local`); the addresses
/// of another computer's coordinator stay plain. `scan` lists this computer's adapters; it runs
/// only when the coordinator runs here (`local`), and it may be slow: not for the UI thread.
pub fn link_addresses_with(
    link: &str,
    local: bool,
    scan: impl FnOnce() -> Vec<LanAddress>,
) -> Vec<String> {
    let adapters = if local { scan() } else { Vec::new() };
    link_ips(link)
        .into_iter()
        .map(|ip| {
            adapters
                .iter()
                .find(|a| a.addr.to_string() == ip)
                .map_or_else(|| ip.clone(), |a| format!("{ip} · {}", a.interface))
        })
        .collect()
}

/// Whether a refused code is to be explained by a missing network: only when the coordinator
/// runs on this computer (`local`) and `scan` finds no adapter. The scan does not run for
/// another computer's coordinator.
pub fn no_network(local: bool, scan: impl FnOnce() -> Vec<LanAddress>) -> bool {
    local && scan().is_empty()
}

/// A certificate fingerprint (hex) as "3B9E…4A21".
#[must_use]
pub fn certificate_text(fingerprint: &str) -> String {
    if fingerprint.len() < 8 || !fingerprint.is_ascii() {
        return fingerprint.to_string();
    }
    format!(
        "{}…{}",
        fingerprint[..4].to_ascii_uppercase(),
        fingerprint[fingerprint.len() - 4..].to_ascii_uppercase()
    )
}

/// The cause shown when no code could be made, in plain words.
pub fn problem_text(state: &CoordinatorState, no_network: bool, error: &str) -> String {
    let error = error.trim();
    if matches!(state, CoordinatorState::Starting) {
        "The coordinator is still starting. Try again in a moment.".to_string()
    } else if !state.is_running() {
        "The coordinator is not running. Start it, then try again.".to_string()
    } else if no_network {
        "This computer has no network connection. Connect to a network, then try again.".to_string()
    } else if error.is_empty() {
        "Something went wrong. Try again.".to_string()
    } else {
        error.to_string()
    }
}
