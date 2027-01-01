//! The join the Help another coordinator page drives, seen through the three things the page
//! asks of it, and the one place that starts it.
//!
//! A real join is a [`crate::join::JoinHandle`]. The window checks start the page with a join
//! they control ([`use_starter`]): one that ends only when the check says so, which is how the
//! order of a stop (the page keeps the join until it has ended) and of a connect (this computer's
//! coordinator stops before the join starts) is shown through the real handlers.

use crate::{
    cli::JoinArgs,
    join::{self, JoinHandle, JoinStatus},
};
use pleochroma_net::enroll::{self, ClaimAnyOutcome};
use std::{cell::RefCell, net::SocketAddr, path::Path, sync::Arc};

/// How the certificate folder of a join is looked at: the problem, if it has one.
pub type FolderCheck = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

/// The look at the real folder ([`join::bundle_problem`]).
pub(super) fn folder_check() -> FolderCheck {
    Arc::new(join::bundle_problem)
}

/// How a pairing code is redeemed at the enrollment addresses of its link.
pub type Claimer =
    Arc<dyn Fn(&str, &[SocketAddr]) -> Result<ClaimAnyOutcome, String> + Send + Sync>;

/// The claim over the network ([`enroll::claim_any`]).
pub(super) fn network_claimer() -> Claimer {
    Arc::new(|token, addrs| enroll::claim_any(token, addrs).map_err(|e| e.to_string()))
}

/// What the page needs of a running join.
pub trait RunningJoin {
    /// What the join is doing now.
    fn status(&self) -> JoinStatus;
    /// Asks the join to end; returns at once.
    fn stop(&self);
    /// Whether the join has ended.
    fn is_finished(&self) -> bool;
}

impl RunningJoin for JoinHandle {
    fn status(&self) -> JoinStatus {
        Self::status(self)
    }

    fn stop(&self) {
        Self::stop(self);
    }

    fn is_finished(&self) -> bool {
        Self::is_finished(self)
    }
}

/// A function that starts a join from its arguments.
pub type JoinStarter = Box<dyn Fn(&JoinArgs) -> Box<dyn RunningJoin>>;

thread_local! {
    /// The starter the window checks put in place of [`join::start`] (UI thread only).
    static STARTER: RefCell<Option<JoinStarter>> = const { RefCell::new(None) };
}

/// Starts a join with `args`: the real one, unless a window check chose its own starter.
pub(super) fn start(args: &JoinArgs) -> Box<dyn RunningJoin> {
    STARTER.with(|slot| match slot.borrow().as_ref() {
        Some(starter) => starter(args),
        None => Box::new(join::start(args)),
    })
}

/// Makes `starter` start every join of the page from now on (for the window checks).
#[cfg(any(test, feature = "test-support"))]
pub fn use_starter(starter: JoinStarter) {
    STARTER.with(|slot| *slot.borrow_mut() = Some(starter));
}

/// Goes back to starting real joins (for the window checks).
#[cfg(any(test, feature = "test-support"))]
pub fn use_real_joins() {
    STARTER.with(|slot| *slot.borrow_mut() = None);
}
