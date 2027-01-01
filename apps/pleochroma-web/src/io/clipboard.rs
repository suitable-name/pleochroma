//! The clipboard: the Angle Sweep dialog's Copy CSV and the figures card's copy hand their
//! text to `platform::out::copy_text`.
//!
//! The browser's Clipboard API exists only on a secure page (`https` or `localhost`), and it
//! may refuse the write (the page has no clipboard permission, or the call is detached from
//! a user gesture). Both arrive as a readable sentence through the callback, which runs on
//! the page's thread once the write has settled.

use std::task::{Context, Poll, Waker};

use crate::platform::{self, out};

/// Copies `text` to the clipboard; `on_done` receives the outcome once the write has
/// settled, or at once when there is no clipboard to write to.
///
/// The write starts within this call, as a user gesture requires.
pub fn copy_text(text: &str, on_done: impl FnOnce(Result<(), String>) + 'static) {
    let mut reply = out::copy_text(text);
    // A page without a clipboard has answered already.
    match reply.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(Err(error)) => on_done(Err(error)),
        Poll::Ready(Ok(())) => platform::spawn_local(async move { on_done(Ok(())) }),
        Poll::Pending => platform::spawn_local(async move { on_done(reply.await) }),
    }
}
