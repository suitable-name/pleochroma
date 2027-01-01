//! Process-wide ordering for the publication of prepared native saves.

use super::real_file;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

const STALL_LIMIT: Duration = Duration::from_secs(120);
const MAX_WAITING: usize = 32;

/// Allocated at snapshot capture, before a picker, solve or preparation can reorder saves.
#[derive(Clone, Debug)]
pub struct WriteRequest {
    order: Arc<Order>,
    epoch: String,
    pub coalescible: bool,
}

impl WriteRequest {
    pub fn new(epoch: &str, coalescible: bool) -> Self {
        let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        registry.next += 1;
        let order = registry.next;
        registry.outstanding.insert(order);
        drop(registry);
        Self {
            order: Arc::new(Order(order)),
            epoch: epoch.to_string(),
            coalescible,
        }
    }

    pub fn order(&self) -> u64 {
        self.order.0
    }
}

#[derive(Debug)]
struct Order(u64);

impl Drop for Order {
    fn drop(&mut self) {
        let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        registry.outstanding.remove(&self.0);
        registry.prune_idle_destinations();
    }
}

#[derive(Default)]
struct Queue {
    active: Option<(u64, Instant)>,
    waiting: BTreeMap<u64, Waiting>,
    published: u64,
}

struct Waiting {
    epoch: String,
    coalescible: bool,
}

impl Queue {
    fn enqueue(&mut self, request: &WriteRequest) -> Result<bool, String> {
        let order = request.order();
        if self.published >= order || self.active.is_some_and(|(active, _)| active >= order) {
            return Ok(false);
        }
        let same_epoch = |other: &Waiting| {
            other.coalescible && request.coalescible && other.epoch == request.epoch
        };
        if self
            .waiting
            .range(order..)
            .any(|(_, other)| same_epoch(other))
        {
            return Ok(false);
        }
        self.waiting.retain(|_, other| !same_epoch(other));
        if self.waiting.len() == MAX_WAITING {
            return Err("Too many saves are waiting for this file. Save again.".to_string());
        }
        self.waiting.insert(
            order,
            Waiting {
                epoch: request.epoch.clone(),
                coalescible: request.coalescible,
            },
        );
        Ok(true)
    }

    fn admit_at(&mut self, order: u64, now: Instant) -> bool {
        if self
            .waiting
            .first_key_value()
            .is_none_or(|(&next, _)| next != order)
            || self
                .active
                .is_some_and(|(_, since)| now.saturating_duration_since(since) < STALL_LIMIT)
        {
            return false;
        }
        self.waiting.remove(&order);
        self.active = Some((order, now));
        true
    }
}

#[derive(Default)]
pub struct Destination {
    queue: Mutex<Queue>,
    changed: Condvar,
}

#[derive(Default)]
struct Registry {
    next: u64,
    outstanding: BTreeSet<u64>,
    destinations: HashMap<PathBuf, Arc<Destination>>,
}

impl Registry {
    /// The queues of the same folder whose name differs from that of `key` at most in letter case.
    fn case_variants(&self, key: &Path) -> Vec<(PathBuf, Arc<Destination>)> {
        let folded = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
        };
        let name = folded(key);
        self.destinations
            .iter()
            .filter(|(other, _)| other.parent() == key.parent() && folded(other) == name)
            .map(|(other, destination)| (other.clone(), Arc::clone(destination)))
            .collect()
    }

    fn prune_idle_destinations(&mut self) {
        let oldest = self.outstanding.first().copied().unwrap_or(u64::MAX);
        // Keep an idle watermark only while an older captured snapshot could still reach it.
        // Live destinations survive window replacement and share publication ownership.
        self.destinations.retain(|_, destination| {
            Arc::get_mut(destination).is_none_or(|idle| {
                idle.queue
                    .get_mut()
                    .unwrap_or_else(PoisonError::into_inner)
                    .published
                    >= oldest
            })
        });
    }
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(|| Mutex::new(Registry::default()));

pub fn destination(path: &Path) -> Arc<Destination> {
    #[cfg(unix)]
    {
        destination_with(path, one_file)
    }
    // Elsewhere the key itself already says which names are one file.
    #[cfg(not(unix))]
    {
        destination_with(path, |_, _| false)
    }
}

/// `destination`, with `one_file` as the question to the drive. The registry is not locked while it
/// is asked: the folder may be on a slow share, and every other save needs the registry.
fn destination_with(path: &Path, one_file: impl Fn(&Path, &Path) -> bool) -> Arc<Destination> {
    let key = destination_key(path);
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    registry.prune_idle_destinations();
    if let Some(known) = registry.destinations.get(&key) {
        return Arc::clone(known);
    }
    // The cloned queues stay in the registry meanwhile: only a queue that nobody holds is pruned.
    let candidates = registry.case_variants(&key);
    // With nothing to ask about, the queue is made under the same lock: two spellings that arrive
    // at once must not both find the registry without the other.
    if candidates.is_empty() {
        return Arc::clone(registry.destinations.entry(key).or_default());
    }
    drop(registry);
    if let Some((_, joined)) = candidates.iter().find(|(other, _)| one_file(other, &key)) {
        return Arc::clone(joined);
    }
    let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(registry.destinations.entry(key).or_default())
}

/// Whether two names of one folder are one directory entry on this drive.
#[cfg(unix)]
fn one_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

fn destination_key(path: &Path) -> PathBuf {
    // A link is followed, because the write replaces the file behind it. A new file needs the
    // same key before and after its creation: a name that does not exist is kept. Names that
    // differ only in letter case are joined in `destination`.
    let path = real_file(path).unwrap_or_else(|_| path.to_path_buf());
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = std::fs::canonicalize(parent)
        .or_else(|_| std::path::absolute(parent))
        .unwrap_or_else(|_| parent.to_path_buf());
    let resolved = path
        .file_name()
        .map_or_else(|| parent.clone(), |name| parent.join(name));
    #[cfg(windows)]
    let resolved = PathBuf::from(windows_path_key(resolved.as_os_str()));
    resolved
}

#[cfg(windows)]
fn windows_path_key(path: &std::ffi::OsStr) -> std::ffi::OsString {
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};

    std::ffi::OsString::from_wide(&windows_key_units(path.encode_wide()))
}

/// The UTF-16 units of a Windows path with the letter case folded.
#[cfg(any(windows, test))]
fn windows_key_units(path: impl IntoIterator<Item = u16>) -> Vec<u16> {
    // Keep unpaired UTF-16 units and avoid expanding one name into another
    // (for example, Straße and STRASSE can be separate directory entries).
    let mut units = Vec::new();
    for decoded in char::decode_utf16(path) {
        match decoded {
            Ok(character) => {
                let mut upper = character.to_uppercase();
                let folded = match (upper.next(), upper.next()) {
                    (Some(single), None) => single,
                    _ => character,
                };
                units.extend_from_slice(folded.encode_utf16(&mut [0; 2]));
            }
            Err(error) => units.push(error.unpaired_surrogate()),
        }
    }
    units
}

impl Destination {
    pub fn acquire(
        &self,
        request: &WriteRequest,
    ) -> Result<Option<WritePermit<'_>>, String> {
        self.acquire_at(request, Instant::now)
    }

    fn acquire_at(
        &self,
        request: &WriteRequest,
        clock: impl Fn() -> Instant,
    ) -> Result<Option<WritePermit<'_>>, String> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let order = request.order();
        if !queue.enqueue(request)? {
            return Ok(None);
        }
        self.changed.notify_all();
        loop {
            let now = clock();
            if !queue.waiting.contains_key(&order) {
                return Ok(None);
            }
            if queue.admit_at(order, now) {
                self.changed.notify_all();
                drop(queue);
                return Ok(Some(WritePermit {
                    destination: self,
                    order,
                }));
            }
            let remaining = queue.active.map_or(Duration::ZERO, |(_, since)| {
                STALL_LIMIT.saturating_sub(now.saturating_duration_since(since))
            });
            queue = if remaining.is_zero() {
                self.changed
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner)
            } else {
                self.changed
                    .wait_timeout(queue, remaining)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            };
        }
    }
}

pub struct WritePermit<'a> {
    destination: &'a Destination,
    order: u64,
}

impl WritePermit<'_> {
    /// Hold ownership from the final check through replacement and its dependent write-back.
    /// A timeout can revoke a staging owner but cannot revoke a publisher holding this lock.
    pub fn publish<R, T>(
        self,
        replace: impl FnOnce() -> Result<R, String>,
        after_replace: impl FnOnce(R) -> T,
    ) -> Result<Option<T>, String> {
        let mut queue = self
            .destination
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if queue.active.is_none_or(|(order, _)| order != self.order) {
            return Ok(None);
        }
        let published = replace()?;
        queue.published = self.order;
        let outcome = after_replace(published);
        drop(queue);
        Ok(Some(outcome))
    }
}

impl Drop for WritePermit<'_> {
    fn drop(&mut self) {
        let mut queue = self
            .destination
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let owned = queue.active.is_some_and(|(order, _)| order == self.order);
        if owned {
            queue.active = None;
        }
        drop(queue);
        if owned {
            self.destination.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests;
