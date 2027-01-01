//! The remote of a recording run, named by an environment variable.
//!
//! The variable names a `settings.toml` (the owner's
//! own, read once and never written) whose `[settings.remote]` the live renders of the run use
//! next to this computer. The screenshots (`ui_screens`) and the tutorial videos
//! (`tutorial_videos`) read it the same way.

use super::SettingsSeed;
use crate::{bridge::remote::route::MAX_DIALED_ADDRESSES, settings::RemoteEndpoint};
use std::{
    fs, io,
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use toml::{Table, Value};

/// The label the seeded remote carries, so that no shot or video shows the owner's own name for
/// it.
pub const NEUTRAL_REMOTE_NAME: &str = "Render Server";
/// How long the remote may take to accept a connection before the run stays on this computer.
const REACH_TIMEOUT: Duration = Duration::from_secs(3);

/// The remote of a run: the seed text and the words of it nothing on screen may show.
pub struct RemoteSeed {
    /// The whole `settings.toml` of a shot or video that renders with the remote.
    pub seed: String,
    /// The owner's label for the remote and the hosts of all its saved addresses, lower case.
    pub private_words: Vec<String>,
}

impl RemoteSeed {
    /// The settings a shot or video starts from: this remote, or the existing install when
    /// `local` (it shows the remote choices themselves).
    #[must_use]
    pub fn seed_for(remote: Option<&Self>, local: bool) -> SettingsSeed {
        match remote {
            Some(remote) if !local => SettingsSeed::Raw(remote.seed.clone()),
            _ => SettingsSeed::ExistingInstall,
        }
    }

    /// Adds the remote's private words to `words`, each once.
    pub fn extend_private_words(&self, words: &mut Vec<String>) {
        for word in &self.private_words {
            if !words.contains(word) {
                words.push(word.clone());
            }
        }
    }
}

/// Reads the settings file the environment variable `variable` names.
///
/// `Ok(None)` when it is
/// unset, an error sentence when the file cannot be used or the remote accepts a connection on
/// none of its saved addresses within three seconds (the run then stays on this computer). The seed is the
/// existing install (update check declined, as [`SettingsSeed::ExistingInstall`]) with the file's
/// `[settings.remote]` under [`NEUTRAL_REMOTE_NAME`] and Live Compute on Local + Remote. Nothing
/// else of the owner's settings is copied.
///
/// # Errors
///
/// Why the remote is not used, as a sentence without the address.
pub fn remote_from_env(variable: &str) -> Result<Option<RemoteSeed>, String> {
    let Some(path) = std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(None);
    };
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("the settings file cannot be read ({:?})", e.kind()))?;
    seed_from_text(&text, &reachable).map(Some)
}

/// The seed of the settings text `text`; `reach` says whether any of the addresses answers.
///
/// Every error is
/// a sentence without the file's content: a TOML parser's message quotes the offending line,
/// which may be the address.
///
/// # Errors
///
/// Why the remote is not used, as a sentence without the address.
pub fn seed_from_text(
    text: &str,
    reach: &dyn Fn(&[String]) -> bool,
) -> Result<RemoteSeed, String> {
    let root: Table = text
        .parse()
        .map_err(|_| "the settings file is not valid TOML".to_owned())?;
    let remote = root
        .get("settings")
        .and_then(Value::as_table)
        .and_then(|settings| settings.get("remote"))
        .cloned()
        .ok_or("the settings file has no [settings.remote]")?;
    let mut endpoint: RemoteEndpoint = remote
        .try_into()
        .map_err(|_| "the [settings.remote] of the settings file cannot be read".to_owned())?;
    let addresses = endpoint.endpoint_addresses();
    let mut private_words = Vec::new();
    let mut keep = |text: &str| {
        let word = text.trim().to_lowercase();
        if word.chars().count() >= 3 && !private_words.contains(&word) {
            private_words.push(word);
        }
    };
    keep(&endpoint.connection.name);
    for address in std::iter::once(&endpoint.connection.address).chain(&addresses) {
        let address = address.trim();
        keep(pleochroma_net::tls::host_for_server_name(address).unwrap_or(address));
    }
    if addresses.is_empty() {
        return Err("the remote has no address".to_owned());
    }
    if !reach(&addresses[..addresses.len().min(MAX_DIALED_ADDRESSES)]) {
        return Err("the remote does not answer".to_owned());
    }
    NEUTRAL_REMOTE_NAME.clone_into(&mut endpoint.connection.name);
    let remote = Value::try_from(&endpoint)
        .map_err(|_| "the remote cannot be written to a settings file".to_owned())?;

    let mut update_check = Table::new();
    update_check.insert("enabled".to_owned(), Value::Boolean(false));
    let mut settings = Table::new();
    settings.insert("update_check".to_owned(), Value::Table(update_check));
    settings.insert("remote".to_owned(), remote);
    settings.insert(
        "live_compute_target".to_owned(),
        Value::String("Both".to_owned()),
    );
    let mut seed_root = Table::new();
    seed_root.insert("settings".to_owned(), Value::Table(settings));
    let seed = toml::to_string(&seed_root)
        .map_err(|_| "the remote cannot be written to a settings file".to_owned())?;
    Ok(RemoteSeed {
        seed,
        private_words,
    })
}

/// Whether any of `addresses` (`host:port`, an IPv6 host in brackets) accepts a TCP connection
/// within [`REACH_TIMEOUT`] in total, name resolution included.
fn reachable(addresses: &[String]) -> bool {
    any_reachable_within(addresses, REACH_TIMEOUT, |address| {
        address.to_socket_addrs().map(Iterator::collect)
    })
}

/// [`reachable`] with the resolver and the deadline given.
///
/// The addresses are tried side by side, each on its own thread, so a stalled lookup keeps only
/// its own thread. One deadline covers every resolution and every connection attempt, each of
/// which gets what is left of it.
#[must_use]
pub fn any_reachable_within(
    addresses: &[String],
    timeout: Duration,
    resolve: impl Fn(&str) -> io::Result<Vec<SocketAddr>> + Send + Sync + 'static,
) -> bool {
    let deadline = Instant::now() + timeout;
    let resolve = Arc::new(resolve);
    let (sender, receiver) = mpsc::channel();
    for name in addresses {
        let (resolve, sender, name) = (Arc::clone(&resolve), sender.clone(), name.clone());
        std::thread::spawn(move || {
            let answers = resolve(&name).is_ok_and(|found| {
                found.iter().any(|socket| {
                    let left = deadline.saturating_duration_since(Instant::now());
                    !left.is_zero() && TcpStream::connect_timeout(socket, left).is_ok()
                })
            });
            // The receiver may be gone after the deadline; the answer is then of no use.
            sender.send(answers).ok();
        });
    }
    drop(sender);
    loop {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(true) => return true,
            Ok(false) => {}
            // Every thread said no, or the deadline is over.
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests;
