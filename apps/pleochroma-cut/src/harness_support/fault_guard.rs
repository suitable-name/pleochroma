//! One-time test faults and the guards that own them.

use std::{
    sync::{Mutex, PoisonError},
    thread::{self, ThreadId},
};

static UNREACHED: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

struct Armed<T> {
    next: u64,
    faults: Vec<(u64, T)>,
}

/// Stores faults in the order they were armed.
pub struct OneShot<T: 'static> {
    armed: Mutex<Armed<T>>,
}

impl<T: Send> OneShot<T> {
    pub const fn new() -> Self {
        Self {
            armed: Mutex::new(Armed {
                next: 0,
                faults: Vec::new(),
            }),
        }
    }

    pub fn arm(&'static self, value: T, what: impl Into<String>) -> ArmedFault {
        let what = what.into();
        let ticket = {
            let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
            let ticket = armed.next;
            armed.next += 1;
            armed.faults.push((ticket, value));
            ticket
        };
        ArmedFault {
            fault: self,
            ticket,
            what,
            armed_by: thread::current().id(),
        }
    }

    /// Consumes the oldest fault that matches.
    pub fn take_if(&self, wanted: impl Fn(&T) -> bool) -> Option<T> {
        let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
        let index = armed.faults.iter().position(|(_, value)| wanted(value))?;
        Some(armed.faults.remove(index).1)
    }

    pub fn waits(&self, wanted: impl Fn(&T) -> bool) -> bool {
        self.armed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .faults
            .iter()
            .any(|(_, value)| wanted(value))
    }
}

trait Disarm: Sync {
    fn is_armed(&self, ticket: u64) -> bool;
    fn disarm(&self, ticket: u64) -> bool;
}

impl<T: Send> Disarm for OneShot<T> {
    fn is_armed(&self, ticket: u64) -> bool {
        self.armed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .faults
            .iter()
            .any(|(armed, _)| *armed == ticket)
    }

    fn disarm(&self, ticket: u64) -> bool {
        let mut armed = self.armed.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(index) = armed.faults.iter().position(|(armed, _)| *armed == ticket) else {
            return false;
        };
        let removed = armed.faults.remove(index);
        drop(armed);
        drop(removed);
        true
    }
}

/// Keeps one fault armed until the app consumes it or the guard is dropped.
#[must_use = "dropping it disarms the fault"]
pub struct ArmedFault {
    fault: &'static dyn Disarm,
    ticket: u64,
    what: String,
    armed_by: ThreadId,
}

impl ArmedFault {
    /// Whether the app consumed the fault.
    #[must_use]
    pub fn reached(&self) -> bool {
        !self.fault.is_armed(self.ticket)
    }

    /// Removes the fault without a report. Returns whether it was still armed.
    #[must_use]
    pub fn withdraw(self) -> bool {
        self.fault.disarm(self.ticket)
    }
}

impl Drop for ArmedFault {
    fn drop(&mut self) {
        if self.fault.disarm(self.ticket) && !thread::panicking() {
            UNREACHED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((self.armed_by, std::mem::take(&mut self.what)));
        }
    }
}

/// Drains the calling thread's reports, in order.
pub(super) fn take_unreached() -> Vec<String> {
    let caller = thread::current().id();
    let mut faults = UNREACHED.lock().unwrap_or_else(PoisonError::into_inner);
    let mut unreached = Vec::new();
    faults.retain_mut(|(armed_by, what)| {
        if *armed_by == caller {
            unreached.push(std::mem::take(what));
            false
        } else {
            true
        }
    });
    unreached
}

#[cfg(test)]
mod tests {
    use super::{OneShot, take_unreached};
    use std::thread;

    #[test]
    fn a_dropped_fault_is_disarmed_and_reported_once() {
        static FAULTS: OneShot<u8> = OneShot::new();

        let fault = FAULTS.arm(1, "unreached one");
        drop(fault);
        assert_eq!(FAULTS.take_if(|_| true), None);
        assert_eq!(take_unreached(), ["unreached one"]);
        assert_eq!(take_unreached(), [] as [String; 0]);

        let fault = FAULTS.arm(2, "consumed two");
        assert_eq!(FAULTS.take_if(|value| *value == 2), Some(2));
        assert!(fault.reached());
        drop(fault);
        assert_eq!(take_unreached(), [] as [String; 0]);

        let three = FAULTS.arm(3, "three");
        let four = FAULTS.arm(4, "four");
        assert_eq!(FAULTS.take_if(|value| *value == 4), Some(4));
        assert!(!three.reached());
        assert!(four.reached());
        assert!(FAULTS.waits(|value| *value == 3));
        assert!(!FAULTS.waits(|value| *value == 4));
        assert_eq!(FAULTS.take_if(|value| *value == 9), None);
        drop(three);
        drop(four);
        assert_eq!(take_unreached(), ["three"]);

        assert!(FAULTS.arm(5, "withdrawn").withdraw());
        let fault = FAULTS.arm(6, "consumed six");
        assert_eq!(FAULTS.take_if(|value| *value == 6), Some(6));
        assert!(!fault.withdraw());
        assert_eq!(take_unreached(), [] as [String; 0]);

        let fault = FAULTS.arm(7, "dropped elsewhere");
        let other_thread = thread::spawn(move || {
            drop(fault);
            take_unreached()
        });
        assert!(matches!(other_thread.join(), Ok(faults) if faults.is_empty()));
        assert_eq!(take_unreached(), ["dropped elsewhere"]);
    }

    #[test]
    fn matching_faults_and_reports_keep_their_order() {
        static FAULTS: OneShot<u8> = OneShot::new();

        let first = FAULTS.arm(1, "first");
        let second = FAULTS.arm(2, "second");
        let third = FAULTS.arm(3, "third");
        assert_eq!(FAULTS.take_if(|_| true), Some(1));
        assert!(first.reached());
        assert!(!second.reached());
        drop(third);
        drop(second);
        assert_eq!(take_unreached(), ["third", "second"]);
    }
}
