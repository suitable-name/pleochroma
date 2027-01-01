//! Everything the app asks of the browser.
//!
//! Two halves export the same items under the same paths (`platform::db::open`,
//! `platform::small::get`, ...): `browser` on `wasm32`, and `native` for the page tests,
//! whose module doc holds the table of signatures. No other module of the app names the
//! browser, apart from the wasm start function in `app`, and no other module chooses
//! between the two targets.
//!
//! The types both halves use are declared here, once.

use std::{future::Future, pin::Pin};

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;

#[cfg(target_arch = "wasm32")]
pub use browser::{
    console, db, delay, epoch_ms, files, locks, monotonic, net, out, page, quota, random_bytes,
    small, spawn_local, wall_seconds,
};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    console, db, delay, epoch_ms, files, locks, monotonic, net, out, page, quota, random_bytes,
    small, spawn_local, wall_seconds,
};

/// What a call into the browser comes to later. It holds the page's values, so it is not
/// `Send`.
pub type Reply<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// The failure text of [`quota`] in a browser that has no `StorageManager`.
pub const NO_STORAGE_MANAGER: &str = "the browser has no StorageManager";

/// One of the two small string stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// `localStorage`: shared by every tab of the origin and kept across restarts.
    Local,
    /// `sessionStorage`: this tab's, kept across a reload.
    Session,
}

/// The key of a database record.
#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    /// A string key.
    Text(String),
    /// A number key.
    Number(f64),
}

/// The bounds of a set of keys; a missing bound is open-ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyRange {
    /// The smallest key.
    pub lower: Option<Key>,
    /// Whether `lower` itself is left out.
    pub lower_open: bool,
    /// The largest key.
    pub upper: Option<Key>,
    /// Whether `upper` itself is left out.
    pub upper_open: bool,
}

/// What a transaction may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Read only.
    Read,
    /// Read and write.
    Write,
}

/// A stored database value (see the record shapes in the browser half's `db`).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A string.
    Text(String),
    /// A number.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// A `Uint8Array`.
    Bytes(Vec<u8>),
    /// An array.
    List(Vec<Self>),
    /// An object, its fields in order.
    Record(Vec<(String, Self)>),
    /// `null` or `undefined`.
    Nothing,
}

impl Value {
    /// The field `name` of a record; `None` when this is no record, or the field is missing
    /// or holds nothing.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Self> {
        let Self::Record(fields) = self else {
            return None;
        };
        fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value)
            .filter(|value| **value != Self::Nothing)
    }

    /// The text of a string value.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The number of a number value.
    #[must_use]
    pub const fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// The bytes of a byte-array value.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }
}

/// What the file picker is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRequest {
    /// The filter's label.
    pub label: String,
    /// The extensions offered, without dots.
    pub extensions: Vec<String>,
    /// Whether several files may be chosen.
    pub multiple: bool,
}
