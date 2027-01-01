//! Who holds the render pool besides the live view, and who waits.
//!
//! The page's render Workers trace one scene at a time. The live view uses them whenever
//! nobody else holds them; page actions that render a scene of their own borrow the same
//! pool under a [`LeaseBook`] lease:
//!
//! - One borrower at a time.
//! - Previews (the stills queue, compare traces, the color-pattern Stone stage) wait for
//!   anyone, give the pool to an Export PNG, and continue after it.
//! - Export PNG is refused while a render job renders; render jobs wait for anyone.
//! - While anyone holds the pool the live render is paused, and the pool's progress,
//!   pictures and failures go to the holder.
//! - Jobs on the analysis, figures and planner Workers never pause the live render.
//! - A scene is written by the pool's current owner only: the live view while nobody holds
//!   the pool, else the holder's current [`Tenure`] ([`LeaseBook::may_set_scene`]).
//!
//! The rules are pure and tested natively here; the page's `render::lease` executes them
//! and routes the pool's events to the holder.

/// A page action that borrows the render pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Borrower {
    /// Export PNG.
    Export,
    /// The render job runner.
    RenderJob,
    /// The stills queue.
    Stills,
    /// Compare traces.
    CompareTrace,
    /// The color-pattern Stone stage.
    PatternStage,
}

impl Borrower {
    /// Whether this borrower is a preview: it waits for anyone, gives the pool to an Export
    /// PNG, and continues after it.
    #[must_use]
    pub const fn is_preview(self) -> bool {
        matches!(self, Self::Stills | Self::CompareTrace | Self::PatternStage)
    }
}

/// What [`LeaseBook::request`] answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    /// The pool is the borrower's now: it was free, or the borrower already held it.
    Now,
    /// Another borrower holds the pool: this borrower is queued and waits its turn.
    Wait,
    /// The pool stays with `holder`, which cannot be interrupted.
    Refused {
        /// The borrower that keeps the pool.
        holder: Borrower,
    },
    /// The pool was taken from `holder`, which waits at the front of the queue to continue
    /// after the new holder.
    Preempt {
        /// The borrower that lost the pool.
        holder: Borrower,
    },
}

/// One time a borrower holds the pool: from the grant to the release or preemption.
///
/// A borrower that loses the pool and gets it back has a new tenure, so work of the earlier
/// one cannot write the pool with it. Only [`LeaseBook::tenure`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tenure {
    borrower: Borrower,
    grant: u64,
}

impl Tenure {
    /// The borrower that holds the pool in this tenure.
    #[must_use]
    pub const fn borrower(self) -> Borrower {
        self.borrower
    }
}

/// Who is about to set the render pool's scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneWriter {
    /// The live view.
    LiveView,
    /// A borrower, in the tenure its work belongs to.
    Borrower(Tenure),
}

/// Who holds the render pool and who waits for it, in order.
#[derive(Debug, Default)]
pub struct LeaseBook {
    holder: Option<Borrower>,
    waiting: Vec<Borrower>,
    /// How often the pool changed hands.
    grants: u64,
}

impl LeaseBook {
    /// Gives the pool to `holder` (`None`: back to the live view).
    const fn hand_to(&mut self, holder: Option<Borrower>) {
        self.holder = holder;
        self.grants = self.grants.wrapping_add(1);
    }

    /// The holder's current tenure; `None` while the pool is the live view's.
    #[must_use]
    pub fn tenure(&self) -> Option<Tenure> {
        self.holder.map(|borrower| Tenure {
            borrower,
            grant: self.grants,
        })
    }

    /// Whether `writer` owns the pool now and so may set its scene.
    #[must_use]
    pub fn may_set_scene(&self, writer: SceneWriter) -> bool {
        match writer {
            SceneWriter::LiveView => self.holder.is_none(),
            SceneWriter::Borrower(tenure) => self.tenure() == Some(tenure),
        }
    }

    /// Asks the pool for `borrower`.
    ///
    /// A free pool, or one the borrower already holds, is granted at once. An Export PNG
    /// takes the pool from a preview holder, which goes to the front of the queue to
    /// continue afterwards, and is refused while a render job renders. Every other request
    /// queues the borrower (once) behind the current holder.
    #[must_use]
    pub fn request(&mut self, borrower: Borrower) -> Grant {
        let Some(holder) = self.holder else {
            self.hand_to(Some(borrower));
            return Grant::Now;
        };
        if holder == borrower {
            return Grant::Now;
        }
        match borrower {
            Borrower::Export if holder.is_preview() => {
                self.hand_to(Some(Borrower::Export));
                self.waiting.insert(0, holder);
                Grant::Preempt { holder }
            }
            Borrower::Export if holder == Borrower::RenderJob => Grant::Refused { holder },
            _ => {
                if !self.waiting.contains(&borrower) {
                    self.waiting.push(borrower);
                }
                Grant::Wait
            }
        }
    }

    /// Gives the pool back for `borrower`, or withdraws a waiting request.
    ///
    /// A holder hands the pool to the first waiting borrower and returns it; `None` means
    /// nobody waits and the pool goes back to the live view. A waiting borrower is removed
    /// and `None` is returned; for anyone else nothing changes.
    pub fn release(&mut self, borrower: Borrower) -> Option<Borrower> {
        if self.holder != Some(borrower) {
            self.waiting.retain(|queued| *queued != borrower);
            return None;
        }
        let next = if self.waiting.is_empty() {
            None
        } else {
            Some(self.waiting.remove(0))
        };
        self.hand_to(next);
        next
    }

    /// The borrower that holds the pool now; `None` means the pool is the live view's.
    #[must_use]
    pub const fn holder(&self) -> Option<Borrower> {
        self.holder
    }
}

#[cfg(test)]
mod tests;
