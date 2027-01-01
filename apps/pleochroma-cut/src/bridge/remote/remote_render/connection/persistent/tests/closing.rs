//! What the handle says once the connection thread has ended.

use super::*;

/// A panic of the connection thread closes the queue, and asking whether it is open does not ask
/// the settings.
#[test]
fn a_panicking_connection_closes_its_queue() {
    let commands = Arc::new(ConnectionCommands::new(|| -> bool {
        panic!("the settings are gone")
    }));
    let connection = RemoteConnectionHandle {
        worker: WorkerSettings::default(),
        commands: Arc::clone(&commands),
    };
    assert!(connection.is_open());
    serve(&commands, || {
        run_connection(
            &WorkerSettings::default(),
            &commands,
            super::super::super::LIVENESS_TIMEOUT,
        );
    });
    assert!(!connection.is_open());
}
