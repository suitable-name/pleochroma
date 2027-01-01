//! The registry's liveness thread: `PING` idle joined workers and drop the silent ones
//! (see `super::registry`'s module doc comment for the rules).

use super::{
    ping,
    registry::{Registry, WorkerConn},
};
use crate::blocks::thread_start::spawn_named;
use std::{
    sync::{Arc, Weak},
    thread,
    time::Instant,
};

/// Starts the liveness loop: every `tick`, take the due idle connections and ping each
/// one on its own short-lived thread (one slow or dead worker never delays another's
/// ping). Exits once the registry has been dropped.
pub(super) fn spawn(registry: Weak<Registry>) {
    let spawned = spawn_named("coordinator-liveness", move || {
        while let Some(registry) = registry.upgrade() {
            let tick = registry.liveness().tick;
            for (worker_id, conn, deadline) in registry.take_due_pings(Instant::now()) {
                let pinging = Arc::clone(&registry);
                let name = format!("coordinator-ping-{worker_id}");
                // A thread the system refuses takes the connection down with it (it closes);
                // the worker is unregistered and reconnects by itself.
                if let Err(e) = spawn_named(&name, move || {
                    ping_one(&pinging, worker_id, conn, deadline);
                }) {
                    registry.remove(worker_id, &format!("no thread to ping it on ({e})"));
                }
            }
            drop(registry);
            thread::sleep(tick);
        }
    });
    if let Err(e) = spawned {
        tracing::error!("coordinator: could not start the worker liveness thread: {e}");
    }
}

/// Pings one idle connection and either checks it back in (answered in time) or drops
/// it (silent until `deadline`, or broken).
fn ping_one(registry: &Registry, worker_id: u32, mut conn: Box<dyn WorkerConn>, deadline: Instant) {
    let nonce = registry.next_nonce();
    match ping::ping(conn.as_mut(), nonce, deadline) {
        Ok(()) => {
            tracing::trace!("coordinator: worker #{worker_id} answered PING {nonce}");
            registry.check_in(worker_id, conn, Instant::now());
        }
        Err(why) => {
            drop(conn);
            registry.remove(worker_id, &why);
        }
    }
}
