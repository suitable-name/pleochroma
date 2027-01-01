//! Window checks of the pairing link field of Help another coordinator: the link is
//! masked for assistive tools too, and the page forgets it once its code is spent.

use super::support::{field_value, running};
use crate::gui_parts::{expect, labelled, window};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use pleochroma_worker::gui::{
    app::{ActiveBackend, AppWindow, WorkerModeState},
    pages::worker_mode,
};
use slint::ComponentHandle;
use uiprobe::prelude::*;

/// A worker link whose coordinator is nowhere (port 1 of this computer), as the page parses it.
fn worker_link() -> String {
    PairingLink::new(
        PeerRole::Worker,
        "Studio coordinator",
        vec!["127.0.0.1:1".parse().expect("an address")],
        7879,
        "GW1-abcDEF0123456789",
    )
    .build()
    .expect("a link")
}

/// The Help another coordinator page wired to a fake coordinator, a worker link pasted.
fn page_with_link(link: &str) -> Result<AppWindow, Finding> {
    let window = window(7)?;
    let active = ActiveBackend::new(running(|_| {}));
    worker_mode::wire(&window, &active);
    let state = window.global::<WorkerModeState>();
    state.set_link_text(link.into());
    state.invoke_link_edited(link.into());
    pump(200);
    Ok(window)
}

/// The field that holds a valid pairing link gives assistive tools dots, not the link
/// (the code in it is a secret until it is spent); after Show it gives the link.
pub(super) fn the_masked_link_is_not_in_the_accessibility_tree() -> Result<(), Finding> {
    let link = worker_link();
    let window = page_with_link(&link)?;
    expect(
        window.global::<WorkerModeState>().get_link_state() == 1,
        "the pasted link was not taken for a worker link",
    )?;
    let masked = field_value(&window, "Pairing link").unwrap_or_default();
    expect(
        !masked.is_empty() && !masked.contains("GW1-"),
        "the masked link field gives its text to assistive tools",
    )?;
    let show = labelled(&window, "Show");
    let Some(show) = show.first() else {
        return Err(Finding::simple("pages", "the Show button is not drawn"));
    };
    let (at, size) = (show.absolute_position(), show.size());
    crate::click(&window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    expect(
        field_value(&window, "Pairing link").as_deref() == Some(link.as_str()),
        "the shown link field does not give the link",
    )
}

/// Once the code is spent the page forgets the link it held: the field is empty, and
/// Connect, even on a page that is told there is a link, starts no claim.
pub(super) fn a_spent_link_is_forgotten() -> Result<(), Finding> {
    let link = worker_link();
    let window = page_with_link(&link)?;
    let state = window.global::<WorkerModeState>();
    expect(
        state.get_link_state() == 1,
        "the pasted link was not taken for a worker link",
    )?;
    worker_mode::show_claim_failed(true, "That link was used already. Make a new one.");
    pump(300);
    expect(
        state.get_link_text().is_empty() && state.get_link_state() == 0,
        "the spent link stayed in the field",
    )?;
    // The button state of a page that still believes in a link; the page itself holds none.
    state.set_link_state(1);
    state.invoke_connect();
    pump(300);
    expect(
        !state.get_busy(),
        "Connect claimed a link the page should have forgotten",
    )
}
