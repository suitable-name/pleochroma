//! The native half of `platform`: what a page test holds instead of a browser.
//!
//! Everything here is state of the calling thread, so one test thread is one browser tab. It
//! runs on the task queue, clock and console of `pleochroma_web_core::host::native`, and
//! nothing runs by itself: the harness (`crate::harness`) settles the page.
//!
//! # The signatures of `platform`
//!
//! Both halves export these, apart from the items marked "native only", which the app never
//! calls (only the database's own tests and the native index lookups use them). The types of
//! the first block are declared once, in `platform/mod.rs`, and both halves use them:
//!
//! ```text
//! pub type Reply<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;
//! #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Area { Local, Session }
//! #[derive(Debug, Clone, PartialEq)] pub enum Key { Text(String), Number(f64) }
//! #[derive(Debug, Clone, Default, PartialEq)]
//! pub struct KeyRange { pub lower: Option<Key>, pub lower_open: bool,
//!                       pub upper: Option<Key>, pub upper_open: bool }
//! #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Mode { Read, Write }
//! #[derive(Debug, Clone, PartialEq)] pub enum Value { Text(String), Number(f64), Bool(bool),
//!     Bytes(Vec<u8>), List(Vec<Value>), Record(Vec<(String, Value)>), Nothing }
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub struct FileRequest { pub label: String, pub extensions: Vec<String>, pub multiple: bool }
//! ```
//!
//! | Item | Signature |
//! |---|---|
//! | `spawn_local` | `fn(task: impl Future<Output = ()> + 'static)` |
//! | `epoch_ms` | `fn() -> f64` |
//! | `wall_seconds` | `fn(unix_seconds: i64) -> i64` |
//! | `monotonic` | `fn() -> Duration` |
//! | `random_bytes` | `fn() -> [u8; 16]` |
//! | `delay` | `fn(ms: u32) -> Reply<()>` |
//! | `small::get` | `fn(area: Area, key: &str) -> Option<String>` |
//! | `small::set` | `fn(area: Area, key: &str, value: &str) -> bool` |
//! | `small::remove` | `fn(area: Area, key: &str)` |
//! | `small::keys` | `fn(area: Area) -> Vec<String>` |
//! | `db::open` | `fn() -> Reply<Db>` |
//! | `Db::transaction` | `fn(&self, stores: &[&str], mode: Mode) -> Result<Tx, String>` |
//! | `Db::close` | `fn(&self)` |
//! | `Tx::store` | `fn(&self, name: &str) -> Result<Store, String>` |
//! | `Tx::done` | `fn(self) -> Reply<()>` |
//! | `Tx::abort` (native only) | `fn(&self)` |
//! | `Store::get` | `fn(&self, key: &Key) -> Reply<Option<Value>>` |
//! | `Store::get_all` | `fn(&self, range: Option<&KeyRange>) -> Reply<Vec<Value>>` |
//! | `Store::get_all_keys` | `fn(&self, range: Option<&KeyRange>) -> Reply<Vec<Key>>` |
//! | `Store::by_index` (native only) | `fn(&self, name: &str, key: &Key) -> Reply<Option<Value>>` |
//! | `Store::all_by_index` (native only) | `fn(&self, name: &str, key: &Key) -> Reply<Vec<Value>>` |
//! | `Store::put` | `fn(&self, value: Value, key: &Key) -> Result<(), String>` |
//! | `Store::delete` | `fn(&self, key: &Key) -> Result<(), String>` |
//! | `Store::delete_range` | `fn(&self, range: &KeyRange) -> Result<(), String>` |
//! | `Store::clear` (native only) | `fn(&self) -> Result<(), String>` |
//! | `quota::persist` | `fn() -> Reply<bool>` |
//! | `quota::estimate` | `fn() -> Reply<pleochroma_web_core::library_record::StorageEstimate>` |
//! | `files::Picked` | `pub name: String`, `pub size: f64`, `fn read(self) -> Reply<Vec<u8>>` |
//! | `files::pick` | `fn(request: FileRequest) -> Reply<Vec<Picked>>` (dismissed: empty) |
//! | `out::download` | `fn(name: &str, mime: &str, bytes: &[u8]) -> Result<(), String>` |
//! | `out::open_tab` | `fn(url: &str) -> Result<(), String>` |
//! | `out::copy_text` | `fn(text: &str) -> Reply<()>` (writes within the call) |
//! | `net::fetch_text` | `fn(url: &str) -> Reply<String>` (not OK: `Err("HTTP {status}")`) |
//! | `locks::try_hold` | `fn(name: &str) -> Reply<Option<locks::Held>>` (`ifAvailable`) |
//! | `locks::released` | `fn(name: &str) -> Reply<()>` |
//! | `page::size` | `fn() -> (f64, f64)` (CSS pixels) |
//! | `page::device_pixel_ratio` | `fn() -> f64` |
//! | `page::user_agent` | `fn() -> String` |
//! | `page::hardware_concurrency` | `fn() -> f64` |
//! | `page::has_webgpu` | `fn() -> bool` |
//! | `page::on_resize` | `fn(call: impl Fn() + 'static)` |
//! | `page::on_drop` | `fn(call: impl Fn(Vec<files::Picked>) + 'static) -> Result<(), String>` |
//! | `page::on_unload` | `fn(ask: impl Fn() -> Option<&'static str> + 'static) -> Result<(), String>` |
//! | `page::on_pagehide` | `fn(call: impl Fn() + 'static) -> Result<(), String>` |
//! | `page::on_pageshow` | `fn(call: impl Fn(bool) + 'static) -> Result<(), String>` (`persisted`) |
//! | `console::info`, `warn` | `fn(text: &str)` |
//!
//! The browser half has two more items, which only the wasm start function calls:
//! `page::show_fatal(text: &str)` and `console::install()`.
//!
//! `platform/mod.rs` declares this half `pub mod native;` so the harness can reach the seams
//! that are only here (queued picker answers, held database commits and the like).

pub mod console;
pub mod db;
pub mod files;
pub mod locks;
pub mod net;
pub mod out;
pub mod page;
pub mod quota;
pub mod small;

use std::{cell::Cell, time::Duration};

use futures_channel::oneshot;
use pleochroma_web_core::host::native::clock;
pub use pleochroma_web_core::host::native::{clock::wall_seconds, tasks::spawn_local};

use crate::platform::Reply;

thread_local! {
    /// How many random identifiers this browser has handed out.
    static RANDOMS: Cell<u64> = const { Cell::new(0) };
}

/// What a browser keeps when its page is closed or reloaded.
#[derive(Debug, Default)]
pub struct Profile {
    /// `localStorage` and this tab's `sessionStorage`.
    pub small: small::Stored,
    /// The database's committed object stores.
    pub stores: db::Stores,
    /// The schema version the database was last opened at.
    pub database_version: u32,
    /// Downloads, opened tabs and the clipboard.
    pub sent: out::Sent,
    /// Whether persistent storage was granted.
    pub persisted: bool,
    /// The random identifiers handed out so far.
    pub randoms: u64,
    /// The time the clock has run, in milliseconds.
    pub elapsed_ms: u64,
    /// The lock names another tab holds.
    pub locks: std::collections::BTreeSet<String>,
}

/// Gives this thread's page what the browser kept. Call before anything runs on the thread.
pub fn install(profile: Profile) {
    clock::advance(profile.elapsed_ms);
    small::install(profile.small);
    db::install(profile.stores, profile.database_version);
    out::install(profile.sent);
    quota::install(profile.persisted);
    locks::install(profile.locks);
    RANDOMS.set(profile.randoms);
}

/// Takes what outlives the page off this thread and drops the page's listeners.
#[must_use]
pub fn take() -> Profile {
    page::close();
    let (stores, database_version) = db::take();
    Profile {
        small: small::take(),
        stores,
        database_version,
        sent: out::take(),
        persisted: quota::take(),
        randoms: RANDOMS.get(),
        elapsed_ms: u64::try_from(monotonic().as_millis()).unwrap_or(u64::MAX),
        locks: locks::take(),
    }
}

/// `Date.now()`, in milliseconds.
#[must_use]
pub fn epoch_ms() -> f64 {
    clock::epoch_ms()
}


/// The time since the page's clock started.
#[must_use]
pub fn monotonic() -> Duration {
    Duration::from_secs_f64(clock::now_ms() / 1000.0)
}

/// Sixteen bytes that differ on every call: a count, so that a test's identifiers are
/// the same on every run.
#[must_use]
pub fn random_bytes() -> [u8; 16] {
    let count = RANDOMS.get() + 1;
    RANDOMS.set(count);
    let mut bytes = [0; 16];
    bytes[8..].copy_from_slice(&count.to_be_bytes());
    bytes
}

/// Resolves `ms` milliseconds from now, on a Slint timer (Slint's clock is the page's).
pub fn delay(ms: u32) -> Reply<()> {
    let (to, from) = oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(u64::from(ms)), move || {
        // The receiver may be gone: the caller dropped the future.
        let _ = to.send(());
    });
    Box::pin(async move {
        from.await
            .map_err(|_| "the timer was dropped before it fired".to_owned())
    })
}

/// A reply that is there already.
fn ready<T: 'static>(value: Result<T, String>) -> Reply<T> {
    Box::pin(std::future::ready(value))
}
