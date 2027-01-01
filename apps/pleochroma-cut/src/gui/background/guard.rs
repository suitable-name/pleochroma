use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// The readable text of a panic payload.
#[must_use]
pub fn panic_text(payload: &(dyn Any + Send)) -> &str {
    panic_words(payload).unwrap_or("a payload that is not text")
}

/// The text of a payload that is a string slice or a String, when present.
#[must_use]
pub fn panic_words(payload: &(dyn Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

#[cfg(test)]
thread_local! {
    static PANIC_IN: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Makes the next [`guarded`] call of this thread whose `what` is the given one panic with
/// "deliberate" inside its guard.
#[cfg(test)]
pub fn panic_in_next_guard(what: &'static str) {
    PANIC_IN.set(Some(what));
}

#[cfg(test)]
fn panic_if_armed(what: &str) {
    if PANIC_IN.get() == Some(what) {
        PANIC_IN.set(None);
        panic!("deliberate");
    }
}

/// Runs `work` and logs any panic with the name of the operation.
///
/// # Errors
///
/// If `work` panics, returns the readable text of the payload.
pub fn guarded<T>(what: &str, work: impl FnOnce() -> T) -> Result<T, String> {
    #[cfg(test)]
    let work = || {
        panic_if_armed(what);
        work()
    };
    catch_unwind(AssertUnwindSafe(work)).map_err(|payload| {
        let text = panic_text(payload.as_ref());
        tracing::error!("{what} panicked: {text}");
        text.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_armed_guard_panics_once_and_only_for_its_own_name() {
        assert_eq!(guarded("armed", || 1), Ok(1));
        panic_in_next_guard("armed");
        assert_eq!(guarded("another", || 2), Ok(2));
        assert_eq!(guarded("armed", || 3), Err("deliberate".to_owned()));
        assert_eq!(guarded("armed", || 4), Ok(4));
    }

    #[test]
    fn a_panic_becomes_its_text_and_the_caller_goes_on() {
        assert_eq!(guarded("x", || 7), Ok(7));
        assert_eq!(
            guarded("x", || -> u8 { panic!("a {}", 1) }),
            Err("a 1".to_owned())
        );
        assert_eq!(
            guarded("x", || -> u8 { panic!("plain") }),
            Err("plain".to_owned())
        );
        assert_eq!(
            guarded("x", || -> u8 { std::panic::panic_any(5_u32) }),
            Err("a payload that is not text".to_owned())
        );

        let plain: Box<dyn Any + Send> = Box::new("plain");
        let formatted: Box<dyn Any + Send> = Box::new(String::from("a 1"));
        let opaque: Box<dyn Any + Send> = Box::new(5_u32);
        assert_eq!(panic_words(plain.as_ref()), Some("plain"));
        assert_eq!(panic_words(formatted.as_ref()), Some("a 1"));
        assert_eq!(panic_words(opaque.as_ref()), None);
        assert_eq!(crate::harness_effects::panic_text(plain.as_ref()), "plain");
        assert_eq!(crate::harness_effects::panic_text(formatted.as_ref()), "a 1");
        assert_eq!(
            crate::harness_effects::panic_text(opaque.as_ref()),
            "a panic without a text"
        );
    }
}
