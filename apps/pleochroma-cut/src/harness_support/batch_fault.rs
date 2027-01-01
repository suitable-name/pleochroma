//! Makes the next library batch of a kind die by a panic while its fault guard is armed.

use super::fault_guard::{ArmedFault, OneShot};

/// The names of the batch threads that are to panic.
static DYING: OneShot<&'static str> = OneShot::new();

/// Makes the next batch thread called `name` panic once.
pub fn panic_next_batch(name: &'static str) -> ArmedFault {
    DYING.arm(name, format!("the panic of the next {name}"))
}

/// Consumes the fault armed by [`panic_next_batch`] when it is for `name`.
pub fn take_batch_panic(name: &str) -> bool {
    DYING.take_if(|&armed| armed == name).is_some()
}

#[cfg(test)]
mod tests {
    use super::{panic_next_batch, take_batch_panic};

    /// The fault is taken once, and by the batch it names only.
    #[test]
    fn an_armed_batch_panic_is_taken_once_by_its_name() {
        let fault = panic_next_batch("no-such-batch");
        assert!(!take_batch_panic("preview-batch-of-no-test"));
        assert!(!fault.reached());
        assert!(take_batch_panic("no-such-batch"));
        assert!(!take_batch_panic("no-such-batch"));
        assert!(fault.reached());
    }
}
