//! The render-pool lease on the page: the page's one [`LeaseBook`], each borrower's
//! handlers, and the pool's events routed to the holder.
//!
//! The rules are [`LeaseBook`]'s (`pleochroma_web_core::render_lease`). This module holds
//! the page's one book and the handlers its borrowers registered, and executes each
//! [`Grant`]:
//!
//! - A borrower that gets the pool starts with the live view's scene forgotten
//!   ([`live::forget_scene`]), so the pool takes the borrower's scene as a new scene.
//! - A preempted preview hears `lost` before the Export PNG's `granted`.
//! - The last holder's release hands the pool to the next borrower, or asks the live view
//!   to take it again ([`live::request_sync`]).
//!
//! Every handler is called after the thread-local borrows are dropped: a handler may call
//! [`acquire`] or [`release`] itself.

use super::live;
use crate::app::Ctx;
use pleochroma_web_core::{
    host::PictureResult,
    render::Accumulator,
    render_lease::{Borrower, Grant, LeaseBook, SceneWriter, Tenure},
};
use std::{cell::RefCell, rc::Rc};

/// A borrower handler that receives only the app context.
pub type ContextHandler = Rc<dyn Fn(&Ctx)>;
/// A borrower handler that also receives a merged pass.
pub type ProgressHandler = Rc<dyn Fn(&Ctx, &Accumulator)>;
/// A borrower handler that also receives a finished picture.
pub type PictureHandler = Rc<dyn Fn(&Ctx, PictureResult)>;

/// What a borrower answers to the render pool's events.
pub struct Handlers {
    /// The borrower holds the pool: set its scene and start tracing. Runs again when an
    /// Export PNG preempted the borrower and later gave the pool back.
    pub granted: ContextHandler,
    /// A pass of the borrower's scene merged.
    pub progress: ProgressHandler,
    /// A Worker finished a picture for the borrower.
    pub picture: PictureHandler,
    /// A render Worker failed: the borrower ends its job and releases the pool.
    pub failure: ContextHandler,
    /// Another borrower took the pool (an Export PNG preempting a preview).
    pub lost: ContextHandler,
}

/// The page's lease: the book's holder and queue, and every borrower's handlers.
#[derive(Default)]
struct PoolLease {
    book: LeaseBook,
    handlers: Vec<(Borrower, Rc<Handlers>)>,
}

thread_local! {
    static POOL: RefCell<PoolLease> = RefCell::new(PoolLease::default());
}

/// What [`acquire`] does once the book has answered.
enum Next {
    /// The borrower holds the pool now (or again): start it.
    Start,
    /// Another borrower holds the pool: the borrower waits.
    Wait,
    /// The pool cannot be given: nothing stays stored for the borrower.
    Refused(Borrower),
    /// The borrower took the pool from this handler's borrower.
    Preempt {
        /// The preempted holder's handlers, when it had any.
        lost: Option<Rc<Handlers>>,
    },
}

/// Stores `handlers` for `borrower`, replacing an earlier registration of the same
/// borrower.
fn store_handlers(lease: &mut PoolLease, borrower: Borrower, handlers: &Rc<Handlers>) {
    match lease
        .handlers
        .iter_mut()
        .find(|(queued, _)| *queued == borrower)
    {
        Some((_, slot)) => *slot = Rc::clone(handlers),
        None => lease.handlers.push((borrower, Rc::clone(handlers))),
    }
}

/// Drops `borrower`'s handlers.
fn drop_handlers(lease: &mut PoolLease, borrower: Borrower) {
    lease.handlers.retain(|(queued, _)| *queued != borrower);
}

/// `borrower`'s handlers, when registered.
fn handlers_of(lease: &PoolLease, borrower: Borrower) -> Option<Rc<Handlers>> {
    lease
        .handlers
        .iter()
        .find(|(queued, _)| *queued == borrower)
        .map(|(_, handlers)| Rc::clone(handlers))
}

/// The holder's handlers, when there is a holder.
fn holder_handlers(lease: &PoolLease) -> Option<Rc<Handlers>> {
    let holder = lease.book.holder()?;
    handlers_of(lease, holder)
}

/// Asks the render pool for `borrower`, with `handlers` for the pool's events.
///
/// Returns `Err(holder)` when `holder` cannot be interrupted (an Export PNG asked for
/// while a render job renders); nothing stays stored then and the caller shows its
/// refusal. A waiting borrower keeps its handlers until the pool reaches it or it
/// withdraws with [`release`].
pub fn acquire(ctx: &Ctx, borrower: Borrower, handlers: Handlers) -> Result<(), Borrower> {
    let handlers = Rc::new(handlers);
    let next = POOL.with(|lease| {
        let mut lease = lease.borrow_mut();
        store_handlers(&mut lease, borrower, &handlers);
        match lease.book.request(borrower) {
            Grant::Now => Next::Start,
            Grant::Wait => Next::Wait,
            Grant::Refused { holder } => {
                drop_handlers(&mut lease, borrower);
                Next::Refused(holder)
            }
            Grant::Preempt { holder } => Next::Preempt {
                lost: handlers_of(&lease, holder),
            },
        }
    });
    match next {
        Next::Start => {
            live::forget_scene();
            (handlers.granted)(ctx);
            Ok(())
        }
        Next::Wait => Ok(()),
        Next::Refused(holder) => Err(holder),
        Next::Preempt { lost } => {
            if let Some(lost) = lost {
                (lost.lost)(ctx);
            }
            live::forget_scene();
            (handlers.granted)(ctx);
            Ok(())
        }
    }
}

/// Gives the pool back for `borrower`, or withdraws a waiting request.
///
/// A holder that gives the pool back starts the next waiting borrower, or asks the live
/// view to render again when nobody waits.
pub fn release(ctx: &Ctx, borrower: Borrower) {
    let (held, next) = POOL.with(|lease| {
        let mut lease = lease.borrow_mut();
        let held = lease.book.holder() == Some(borrower);
        let next = lease.book.release(borrower);
        drop_handlers(&mut lease, borrower);
        let next = next.map(|holder| (holder, handlers_of(&lease, holder)));
        (held, next)
    });
    if !held {
        return;
    }
    live::forget_scene();
    match next {
        Some((_, Some(next))) => (next.granted)(ctx),
        _ => live::request_sync(ctx),
    }
}

/// The borrower that holds the render pool now; `None` means the pool is the live view's.
pub fn holder() -> Option<Borrower> {
    POOL.with(|lease| lease.borrow().book.holder())
}

/// `borrower`'s current tenure; `None` while it does not hold the pool. A borrower takes it
/// when it starts its work and names it at every scene it sets.
pub fn tenure(borrower: Borrower) -> Option<Tenure> {
    POOL.with(|lease| lease.borrow().book.tenure())
        .filter(|tenure| tenure.borrower() == borrower)
}

/// Whether `writer` owns the pool now (`LeaseBook::may_set_scene`). The one scene delivery
/// (`live_ray`) asks right before it writes.
pub(super) fn may_set_scene(writer: SceneWriter) -> bool {
    POOL.with(|lease| lease.borrow().book.may_set_scene(writer))
}

/// Routes a merged pass to the holder; `true` when a borrower holds the pool.
pub(super) fn route_progress(ctx: &Ctx, acc: &Accumulator) -> bool {
    let Some(handlers) = POOL.with(|lease| holder_handlers(&lease.borrow())) else {
        return false;
    };
    (handlers.progress)(ctx, acc);
    true
}

/// Routes a finished picture to the holder; `true` when a borrower holds the pool.
///
/// The holder's handler takes the result by value, so it gets a copy here; the live view
/// keeps the original when nobody holds the pool.
pub(super) fn route_picture(ctx: &Ctx, result: &PictureResult) -> bool {
    let Some(handlers) = POOL.with(|lease| holder_handlers(&lease.borrow())) else {
        return false;
    };
    (handlers.picture)(ctx, result.clone());
    true
}

/// Routes a render Worker failure to the holder; `true` when a borrower holds the pool.
pub(super) fn route_failure(ctx: &Ctx) -> bool {
    let Some(handlers) = POOL.with(|lease| holder_handlers(&lease.borrow())) else {
        return false;
    };
    (handlers.failure)(ctx);
    true
}
