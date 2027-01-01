//! Reference-counted switches for harness holds.

use std::{
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) struct Switch(AtomicUsize);

impl Switch {
    pub(super) const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    pub(crate) fn is_on(&self) -> bool {
        self.0.load(Ordering::Acquire) > 0
    }

    pub(super) fn hold(&'static self) -> SwitchHold {
        self.0.fetch_add(1, Ordering::AcqRel);
        SwitchHold(self)
    }
}

/// Keeps one harness switch on until dropped.
#[must_use]
pub struct SwitchHold(&'static Switch);

impl SwitchHold {
    pub(super) fn is_of(&self, switch: &'static Switch) -> bool {
        ptr::eq(self.0, switch)
    }
}

impl Drop for SwitchHold {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Puts `new` into `list` and takes out the entries `same` accepts.
///
/// The new entry is in the list before the old ones end. The caller drops them after the list is
/// free again.
pub(super) fn replace_same<T>(list: &mut Vec<T>, new: T, same: impl Fn(&T) -> bool) -> Vec<T> {
    let old = list.extract_if(.., |entry| same(entry)).collect();
    list.push(new);
    old
}

#[cfg(test)]
mod tests {
    use super::{Switch, replace_same};
    use std::panic::catch_unwind;

    struct Held {
        job: u8,
        name: &'static str,
    }

    fn names(held: &[Held]) -> Vec<&'static str> {
        held.iter().map(|one| one.name).collect()
    }

    #[test]
    fn a_new_hold_takes_the_place_of_the_old_one_without_a_gap() {
        let mut list = vec![Held { job: 1, name: "a" }, Held { job: 2, name: "b" }];
        let old = replace_same(&mut list, Held { job: 1, name: "c" }, |one| one.job == 1);
        assert_eq!(names(&old), ["a"]);
        assert_eq!(names(&list), ["b", "c"]);

        let old = replace_same(&mut list, Held { job: 3, name: "d" }, |one| one.job == 3);
        assert_eq!(names(&old), [] as [&str; 0]);
        assert_eq!(names(&list), ["b", "c", "d"]);

        let mut empty = Vec::new();
        let old = replace_same(&mut empty, Held { job: 1, name: "e" }, |one| one.job == 1);
        assert_eq!(names(&old), [] as [&str; 0]);
        assert_eq!(names(&empty), ["e"]);
    }

    #[test]
    fn a_switch_is_on_while_any_holder_lives() {
        static SWITCH: Switch = Switch::new();
        static OTHER: Switch = Switch::new();

        assert!(!SWITCH.is_on());
        assert!(!OTHER.is_on());
        let a = SWITCH.hold();
        assert!(SWITCH.is_on());
        let b = SWITCH.hold();
        assert!(a.is_of(&SWITCH));
        assert!(!a.is_of(&OTHER));
        assert!(!OTHER.is_on());

        drop(a);
        assert!(SWITCH.is_on());
        drop(b);
        assert!(!SWITCH.is_on());

        let result = catch_unwind(|| {
            let _hold = SWITCH.hold();
            assert!(SWITCH.is_on());
            panic!("wanted");
        });
        assert!(matches!(result, Err(payload) if payload.downcast_ref::<&str>() == Some(&"wanted")));
        assert!(!SWITCH.is_on());
        assert!(!OTHER.is_on());
    }
}
