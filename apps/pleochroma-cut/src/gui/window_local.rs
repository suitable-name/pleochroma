//! Window-owned thread-locals that register themselves on first use.

use std::{
    cell::{Cell, RefCell},
    mem,
    thread::LocalKey,
};

#[derive(Default)]
pub struct Slot<T> {
    value: RefCell<T>,
    held: Cell<bool>,
}

pub struct WindowLocal<T: 'static> {
    name: &'static str,
    key: fn() -> &'static LocalKey<Slot<T>>,
    holds: fn(&T) -> bool,
}

trait Holder {
    fn name(&self) -> &'static str;
    fn release(&self) -> bool;
    fn holds(&self) -> bool;
}

thread_local! {
    static HELD: RefCell<Vec<&'static dyn Holder>> = const { RefCell::new(Vec::new()) };
}

macro_rules! window_local {
    ($($(#[$attr:meta])* $vis:vis static $name:ident: $type:ty, holds: $holds:expr;)+) => {
        $(
            $(#[$attr])*
            $vis static $name: $crate::gui::window_local::WindowLocal<$type> = {
                ::std::thread_local! {
                    static SLOT: $crate::gui::window_local::Slot<$type> =
                        $crate::gui::window_local::Slot::default();
                }
                $crate::gui::window_local::WindowLocal::<$type>::new(
                    concat!(module_path!(), " ", stringify!($name)),
                    || &SLOT,
                    $holds,
                )
            };
        )+
    };
}

pub(crate) use window_local;

impl<T: Default + 'static> WindowLocal<T> {
    pub(crate) const fn new(
        name: &'static str,
        key: fn() -> &'static LocalKey<Slot<T>>,
        holds: fn(&T) -> bool,
    ) -> Self {
        Self { name, key, holds }
    }

    fn hold(&'static self, slot: &Slot<T>) {
        if !slot.held.replace(true) {
            HELD.with_borrow_mut(|held| held.push(self));
        }
    }

    pub(crate) fn with<R>(&'static self, read: impl FnOnce(&T) -> R) -> R {
        (self.key)().with(|slot| {
            self.hold(slot);
            read(&slot.value.borrow())
        })
    }

    pub(crate) fn with_mut<R>(&'static self, change: impl FnOnce(&mut T) -> R) -> R {
        (self.key)().with(|slot| {
            self.hold(slot);
            change(&mut slot.value.borrow_mut())
        })
    }

    pub(crate) fn try_with_mut<R>(&'static self, change: impl FnOnce(&mut T) -> R) -> Option<R> {
        (self.key)().with(|slot| {
            self.hold(slot);
            let mut value = slot.value.try_borrow_mut().ok()?;
            Some(change(&mut value))
        })
    }

    pub(crate) fn set(&'static self, value: T) {
        let old = self.with_mut(|slot| mem::replace(slot, value));
        drop(old);
    }

    pub(crate) fn take(&'static self) -> T {
        self.with_mut(mem::take)
    }

    /// Reads the current value without registering the holder for release.
    pub(crate) fn peek<R>(&'static self, read: impl FnOnce(&T) -> R) -> R {
        (self.key)().with(|slot| read(&slot.value.borrow()))
    }
}

impl<T: Default + 'static> Holder for WindowLocal<T> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn release(&self) -> bool {
        (self.key)().with(|slot| {
            let Ok(mut value) = slot.value.try_borrow_mut() else {
                return false;
            };
            let old = mem::take(&mut *value);
            slot.held.set(false);
            drop(value);
            drop(old);
            true
        })
    }

    fn holds(&self) -> bool {
        (self.key)().with(|slot| {
            slot.value
                .try_borrow()
                .map_or(true, |value| (self.holds)(&value))
        })
    }
}

/// Releases the current thread's holders, newest first. Dropping a value can register more holders.
pub fn release_all() {
    for _ in 0..8 {
        let mut pass = HELD.with_borrow_mut(mem::take);
        let count = pass.len();
        if count == 0 {
            return;
        }

        // Retain failures in registration order, in front of holders registered during this pass.
        pass.reverse();
        pass.retain(|holder| !holder.release());
        let released = pass.len() < count;
        pass.reverse();
        let empty = HELD.with_borrow_mut(|held| {
            if !pass.is_empty() {
                pass.append(held);
                *held = pass;
            }
            held.is_empty()
        });
        if empty {
            return;
        }
        if !released {
            break;
        }
    }

    let survivors = held();
    if !survivors.is_empty() {
        tracing::error!("window state survived the release: {}", survivors.join(", "));
    }
}

/// Names the current thread's registered holders that still retain window state.
pub fn held() -> Vec<&'static str> {
    let holders = HELD.with_borrow(Clone::clone);
    holders
        .into_iter()
        .filter(|holder| holder.holds())
        .map(Holder::name)
        .collect()
}

#[cfg(test)]
pub fn registered() -> Vec<&'static str> {
    HELD.with_borrow(|held| held.iter().map(|holder| holder.name()).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::{held, registered, release_all};

    window_local! {
        static NAMES: Vec<u32>, holds: |names| !names.is_empty();
    }

    #[test]
    fn a_released_holder_is_empty_and_no_longer_held() {
        let name = concat!(module_path!(), " NAMES");
        NAMES.with_mut(|names| names.push(1));
        NAMES.with_mut(|names| names.push(1));
        assert_eq!(registered(), [name]);
        assert_eq!(held(), [name]);

        release_all();
        assert!(NAMES.peek(Vec::is_empty));
        assert_eq!(registered(), [] as [&str; 0]);
        assert_eq!(held(), [] as [&str; 0]);

        NAMES.with_mut(|names| names.push(2));
        assert_eq!(held(), [name]);
        NAMES.peek(|names| assert_eq!(names, &[2]));
        release_all();
    }

    #[test]
    fn releasing_one_holder_may_use_another() {
        struct Uses;

        impl Drop for Uses {
            fn drop(&mut self) {
                FIRST.peek(|_| ());
                SECOND.with_mut(|log| log.push(1));
            }
        }

        struct Tells(&'static str, mpsc::Sender<&'static str>);

        impl Drop for Tells {
            fn drop(&mut self) {
                let _ = self.1.send(self.0);
            }
        }

        window_local! {
            static FIRST: Option<Uses>, holds: Option::is_some;
            static SECOND: Vec<u32>, holds: |log| !log.is_empty();
            static A: Option<Tells>, holds: Option::is_some;
            static B: Option<Tells>, holds: Option::is_some;
        }

        FIRST.set(Some(Uses));
        release_all();
        assert!(FIRST.peek(Option::is_none));
        assert!(SECOND.peek(Vec::is_empty));
        assert_eq!(registered(), [] as [&str; 0]);

        let (sender, receiver) = mpsc::channel();
        A.set(Some(Tells("A", sender.clone())));
        B.set(Some(Tells("B", sender)));
        release_all();
        assert_eq!(receiver.try_recv(), Ok("B"));
        assert_eq!(receiver.try_recv(), Ok("A"));
    }

    #[test]
    fn a_peek_does_not_hold_and_a_timer_start_does() {
        window_local! {
            static PEEK: u32, holds: |_| false;
            static WITH: u32, holds: |_| false;
            static WITH_MUT: u32, holds: |_| false;
            static TRY_WITH_MUT: u32, holds: |_| false;
            static SET: u32, holds: |_| false;
            static TAKE: u32, holds: |_| false;
            static TIMER: slint::Timer, holds: slint::Timer::running;
        }

        fn assert_registered(name: &str) {
            assert_eq!(registered(), [name]);
            assert_eq!(held(), [] as [&str; 0]);
            release_all();
        }

        assert_eq!(PEEK.peek(|value| *value), 0);
        assert_eq!(registered(), [] as [&str; 0]);
        assert_eq!(held(), [] as [&str; 0]);

        assert_eq!(WITH.with(|value| *value), 0);
        assert_registered(concat!(module_path!(), " WITH"));
        WITH_MUT.with_mut(|value| *value = 1);
        assert_registered(concat!(module_path!(), " WITH_MUT"));
        assert_eq!(TRY_WITH_MUT.try_with_mut(|value| *value = 1), Some(()));
        assert_registered(concat!(module_path!(), " TRY_WITH_MUT"));
        SET.set(3);
        assert_eq!(registered(), [concat!(module_path!(), " SET")]);
        assert_eq!(held(), [] as [&str; 0]);
        assert_eq!(SET.take(), 3);
        assert_eq!(SET.peek(|value| *value), 0);
        assert_registered(concat!(module_path!(), " SET"));
        assert_eq!(TAKE.take(), 0);
        assert_registered(concat!(module_path!(), " TAKE"));

        TIMER.with(|_| ());
        assert_registered(concat!(module_path!(), " TIMER"));
    }

    #[test]
    fn a_holder_in_use_stays_and_is_still_named() {
        struct Again(u32);

        impl Drop for Again {
            fn drop(&mut self) {
                if self.0 > 0 {
                    HOLDER.set(Some(Self(self.0 - 1)));
                }
            }
        }

        window_local! {
            static HOLDER: Option<Again>, holds: Option::is_some;
        }

        NAMES.set(vec![1]);
        NAMES.with(|_| release_all());
        assert_eq!(held(), [concat!(module_path!(), " NAMES")]);
        NAMES.peek(|names| assert_eq!(names, &[1]));
        release_all();
        assert!(NAMES.peek(Vec::is_empty));
        assert_eq!(held(), [] as [&str; 0]);

        assert_eq!(NAMES.with_mut(|_| NAMES.try_with_mut(|_| ())), None);
        assert_eq!(NAMES.try_with_mut(|names| names.len()), Some(0));

        HOLDER.set(Some(Again(10)));
        release_all();
        assert_eq!(held(), [concat!(module_path!(), " HOLDER")]);
        assert_eq!(
            HOLDER.peek(|holder| holder.as_ref().map(|again| again.0)),
            Some(2)
        );
        release_all();
        assert!(HOLDER.peek(Option::is_none));
        assert_eq!(held(), [] as [&str; 0]);
    }

    #[test]
    fn a_holder_is_named_only_while_it_holds() {
        window_local! {
            static LEVEL: u32, holds: |level| *level > 1;
            static SEEN: Option<u32>, holds: |_| false;
        }

        let name = concat!(module_path!(), " LEVEL");
        LEVEL.set(1);
        assert_eq!(held(), [] as [&str; 0]);
        assert_eq!(registered(), [name]);
        LEVEL.set(2);
        assert_eq!(held(), [name]);
        assert_eq!(LEVEL.with_mut(|_| held()), [name]);
        SEEN.set(Some(7));
        assert_eq!(held(), [name]);

        release_all();
        assert_eq!(SEEN.peek(|seen| *seen), None);
        assert_eq!(registered(), [] as [&str; 0]);
    }
}
