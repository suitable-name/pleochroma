//! The session bus as the source of the tray host's comings and goings (every Unix desktop but
//! macOS: Linux and the BSDs).
//!
//! The tray host is whoever owns `org.kde.StatusNotifierWatcher` on the session bus. The bus
//! says when that name changes hands (`NameOwnerChanged`), so nothing polls: the owner is read
//! once and every later change is a signal this module hands on, blocking until it comes.

use super::HostEvents;
use futures_lite::StreamExt;
use zbus::{
    Connection, block_on,
    fdo::{DBusProxy, NameOwnerChangedStream},
    names::{BusName, UniqueName},
};

/// The name of the status notifier host's watcher on the session bus.
const HOST_NAME: &str = "org.kde.StatusNotifierWatcher";

/// One connection to the session bus, subscribed to the owner changes of [`HOST_NAME`].
///
/// The connection is made on the thread that shows the tray and read on the one that watches
/// the host: between the calls of [`block_on`] zbus runs it on a thread of its own.
struct BusEvents {
    /// Keeps the connection, and so the subscription, open.
    _connection: Connection,
    /// Whether the name had an owner when the subscription was made.
    owned: bool,
    /// Each owner change of the name; ends with the connection.
    changes: NameOwnerChangedStream,
}

impl HostEvents for BusEvents {
    fn owned_at_start(&self) -> bool {
        self.owned
    }

    fn next_change(&mut self) -> Option<bool> {
        block_on(async {
            while let Some(signal) = self.changes.next().await {
                // A signal whose arguments cannot be read says nothing about the host.
                if let Ok(args) = signal.args() {
                    let new_owner = args.new_owner().as_ref();
                    return Some(owned_after(new_owner.map(UniqueName::as_str)));
                }
            }
            None
        })
    }
}

/// Connects to the session bus and subscribes before it reads the owner, so no change falls
/// between the two. `None` (logged once) when there is no session bus.
pub(super) fn connect() -> Option<Box<dyn HostEvents>> {
    match block_on(open()) {
        Ok(events) => Some(Box::new(events)),
        Err(e) => {
            tracing::info!("no session bus for the tray host, the tray stays off: {e}");
            None
        }
    }
}

/// Whether the watched name has an owner after a `NameOwnerChanged` whose new owner is
/// `new_owner`: none, or the empty name some bus implementations send for it, means the host
/// went away.
fn owned_after(new_owner: Option<&str>) -> bool {
    new_owner.is_some_and(|name| !name.is_empty())
}

async fn open() -> Result<BusEvents, Box<dyn std::error::Error>> {
    let connection = Connection::session().await?;
    let bus = DBusProxy::new(&connection).await?;
    let changes = bus
        .receive_name_owner_changed_with_args(&[(0, HOST_NAME)])
        .await?;
    let owned = bus.name_has_owner(BusName::try_from(HOST_NAME)?).await?;
    Ok(BusEvents {
        _connection: connection,
        owned,
        changes,
    })
}

#[cfg(test)]
mod tests {
    use super::owned_after;

    /// The owner change of the watcher name maps to "has a host" by its new owner: a
    /// name means the host came, none or an empty name means it left. Fails when a vanished
    /// owner (`None`, `""`) is read as a host, or a unique name as none.
    #[test]
    fn a_new_owner_means_a_host_and_none_or_empty_means_none() {
        let table: [(Option<&str>, bool); 4] = [
            (Some(":1.42"), true),
            (Some("org.kde.StatusNotifierWatcher"), true),
            (Some(""), false),
            (None, false),
        ];
        for (new_owner, owned) in table {
            assert_eq!(owned_after(new_owner), owned, "{new_owner:?}");
        }
    }
}
