//! The file picker: it answers with what the test queued.

use std::{cell::RefCell, collections::VecDeque};

use super::ready;
pub use crate::platform::FileRequest;
use crate::platform::Reply;

/// A picked or dropped file, not yet read.
#[derive(Debug, Clone)]
pub struct Picked {
    /// The file's name, without a directory.
    pub name: String,
    /// Its size in bytes, known before it is read.
    pub size: f64,
    bytes: Vec<u8>,
}

impl Picked {
    /// The file `name` holding `bytes`.
    #[must_use]
    pub fn new(name: &str, bytes: Vec<u8>) -> Self {
        Self {
            name: name.to_owned(),
            size: bytes.len() as f64,
            bytes,
        }
    }

    /// Reads the whole file.
    pub fn read(self) -> Reply<Vec<u8>> {
        ready(Ok(self.bytes))
    }
}

thread_local! {
    static ANSWERS: RefCell<VecDeque<Vec<Picked>>> = const { RefCell::new(VecDeque::new()) };
    static REQUESTS: RefCell<Vec<FileRequest>> = const { RefCell::new(Vec::new()) };
}

/// Opens the picker. With no queued answer the user dismisses it: no file.
pub fn pick(request: FileRequest) -> Reply<Vec<Picked>> {
    let mut files = ANSWERS
        .with_borrow_mut(VecDeque::pop_front)
        .unwrap_or_default();
    if !request.multiple {
        files.truncate(1);
    }
    REQUESTS.with_borrow_mut(|requests| requests.push(request));
    ready(Ok(files))
}

/// Queues the answer to the next picker that opens.
pub fn answer_next(files: Vec<Picked>) {
    ANSWERS.with_borrow_mut(|answers| answers.push_back(files));
}

/// Every picker opened on this page, oldest first.
#[must_use]
pub fn requests() -> Vec<FileRequest> {
    REQUESTS.with_borrow(Clone::clone)
}
