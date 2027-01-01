//! Refused starts of the threads that talk to a coordinator.

use super::super::{CAUSE, Row, STEP_BOUND, run_row};
use crate::support::Ctx;
use pleochroma_cut::{MainWindow, RemoteWorkerModel, WorkerItem, harness_support};
use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    io,
    net::{Shutdown, SocketAddr, TcpListener},
};

pub(super) fn a_refused_worker_request_does_not_hold_the_form(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RemoteWorkerModel>();
    model.invoke_open_dialog();
    if !ctx.wait_for("the worker dialog opens", STEP_BOUND, || model.get_dialog_open()) {
        return;
    }
    if pairing(ctx, &ui) {
        enrollment(ctx, &ui);
    }
    model.invoke_close_dialog();
}

fn closed_enrollment_peer(ctx: &mut Ctx<'_>) -> Option<(TcpListener, SocketAddr)> {
    let listen = || {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        Ok::<_, io::Error>((listener, address))
    };
    match listen() {
        Ok(peer) => Some(peer),
        Err(error) => {
            ctx.expect(false, "enrollment-fixture", format!("Could not open a loopback listener: {error}"));
            None
        }
    }
}

fn close_next_connection(listener: &TcpListener, accepted: &Cell<bool>) {
    if !accepted.get() && let Ok((socket, _)) = listener.accept() {
        let _ = socket.shutdown(Shutdown::Both);
        accepted.set(true);
    }
}

fn enrollment_test_token() -> String {
    use pleochroma_net::token::{SECRET_LEN, encode};
    encode(&[3; SECRET_LEN], &[0; 32])
}

fn pairing(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    const PASTE: i32 = 0;
    const PAIRING: i32 = 2;
    let model = ui.global::<RemoteWorkerModel>();
    let Some((peer, address)) = closed_enrollment_peer(ctx) else {
        return false;
    };
    let token = enrollment_test_token();
    let link = PairingLink::new(
        PeerRole::Viewer,
        "Test Coordinator",
        vec![address],
        address.port(),
        &token,
    )
    .build()
    .expect("a pairing fixture");
    let started = Cell::new(false);
    let accepted = Cell::new(false);
    let start = || {
        model.invoke_read_pairing_link(link.as_str().into());
        model.invoke_confirm_pairing();
        started.set(model.get_pair_stage() == PAIRING);
    };
    let done = run_row(ctx, &Row {
        thread: "worker-pairing",
        start: &start,
        told: &|| {
            let text = model.get_pair_error();
            started.get() && text.starts_with("The pairing could not be finished") && text.contains(CAUSE)
        },
        free: &|| model.get_pair_stage() == PASTE,
        again: &|| {
            close_next_connection(&peer, &accepted);
            let text = model.get_pair_error();
            started.get() && accepted.get() && model.get_pair_stage() == PASTE
                && text.starts_with("Pairing failed:")
        },
    });
    model.invoke_cancel_pairing();
    done
}

fn enrollment(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RemoteWorkerModel>();
    let Some((peer, address)) = closed_enrollment_peer(ctx) else {
        return;
    };
    let token = enrollment_test_token();
    let expected = format!("Could not establish a secure connection to {address}:");
    let started = Cell::new(false);
    let accepted = Cell::new(false);
    run_row(ctx, &Row {
        thread: "worker-enrollment",
        start: &|| {
            model.invoke_claim_token(address.to_string().into(), token.as_str().into());
            started.set(model.get_claiming_token());
        },
        told: &|| {
            let text = model.get_claim_result_text();
            started.get() && text.starts_with("The token could not be redeemed") && text.contains(CAUSE)
        },
        free: &|| !model.get_claiming_token(),
        again: &|| {
            close_next_connection(&peer, &accepted);
            let text = model.get_claim_result_text();
            started.get() && accepted.get() && !model.get_claiming_token()
                && text.starts_with(expected.as_str())
        },
    });
}

/// Save checks the certificate folder on a thread of its own, never on the window thread, and a
/// refused thread says why and leaves Save usable.
pub(super) fn saving_the_coordinator_never_reads_the_disk_on_the_window_thread(
    ctx: &mut Ctx<'_>,
) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let model = ui.global::<RemoteWorkerModel>();
    // The position of the log before the latest Save, so that an earlier message cannot answer.
    let mark = Cell::new(harness_support::message_mark());
    let said = |kind: &str, sentence: &str| {
        harness_support::messages_since(mark.get())
            .iter()
            .any(|message| message.kind == kind && message.text.starts_with(sentence))
    };
    let save = || {
        mark.set(harness_support::message_mark());
        model.invoke_save_remote(WorkerItem {
            name: "Studio PC".into(),
            address: "127.0.0.1:1".into(),
            cert_dir: "/no/such/place".into(),
            ..WorkerItem::default()
        });
    };
    let saved = || said("success", "Remote coordinator saved.") && !model.get_saving_remote();
    let _ = harness_support::take_window_thread_work();
    save();
    if !ctx.wait_for("the coordinator is saved", STEP_BOUND, saved) {
        return;
    }
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "save-on-window-thread",
        format!("Save did blocking work on the window thread: {work:?}"),
    );
    let row = Row {
        thread: "remote-save-check",
        start: &save,
        told: &|| said("error", "The coordinator could not be saved: "),
        free: &|| !model.get_saving_remote(),
        again: &saved,
    };
    run_row(ctx, &row);
}
