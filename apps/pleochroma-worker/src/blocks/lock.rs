//! Recover data from poisoned worker locks. The shared state stays usable after a panic,
//! and a panic in one thread must not bring down every later caller.

use std::{
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        WaitTimeoutResult,
    },
    time::Duration,
};

/// Lock a mutex, including a poisoned one.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Take the data when the last user owns the mutex.
pub fn into_inner<T>(mutex: Mutex<T>) -> T {
    mutex.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// Borrow the data for reading, even after a writer panicked.
pub fn read<T: ?Sized>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Borrow the data for writing, even after a writer panicked.
pub fn write<T: ?Sized>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

/// Wait for a notification and recover the guard on reacquisition.
pub fn wait<'a, T>(cv: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    cv.wait(guard).unwrap_or_else(PoisonError::into_inner)
}

/// Wait while the predicate holds, recovering the guard if poisoned.
pub fn wait_while<'a, T>(
    cv: &Condvar,
    guard: MutexGuard<'a, T>,
    condition: impl FnMut(&mut T) -> bool,
) -> MutexGuard<'a, T> {
    cv.wait_while(guard, condition)
        .unwrap_or_else(PoisonError::into_inner)
}

/// Keep both the guard and the timeout result when reacquisition reports poison.
pub fn wait_timeout<'a, T>(
    cv: &Condvar,
    guard: MutexGuard<'a, T>,
    limit: Duration,
) -> (MutexGuard<'a, T>, WaitTimeoutResult) {
    cv.wait_timeout(guard, limit)
        .unwrap_or_else(PoisonError::into_inner)
}

/// As for a timed wait, with a predicate checked under the lock.
pub fn wait_timeout_while<'a, T>(
    cv: &Condvar,
    guard: MutexGuard<'a, T>,
    limit: Duration,
    condition: impl FnMut(&mut T) -> bool,
) -> (MutexGuard<'a, T>, WaitTimeoutResult) {
    cv.wait_timeout_while(guard, limit, condition)
        .unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{panic::catch_unwind, sync::Arc};

    fn poisoned_mutex() -> Mutex<u8> {
        let mutex = Mutex::new(7);
        let panicked = catch_unwind(|| {
            let _guard = mutex.lock().expect("the first lock is clean");
            panic!("a panic while the lock is held");
        });
        assert!(panicked.is_err());
        assert!(mutex.is_poisoned());
        mutex
    }

    #[test]
    fn a_poisoned_mutex_still_locks() {
        let mutex = poisoned_mutex();
        assert_eq!(*lock(&mutex), 7);
        assert_eq!(into_inner(mutex), 7);
    }

    #[test]
    fn a_poisoned_rwlock_still_reads_and_writes() {
        fn fail_writer(value: &mut i32) -> ! {
            *value = 2;
            panic!("writer failed");
        }

        let data = RwLock::new(1);
        let panicked = catch_unwind(|| fail_writer(&mut data.write().expect("first write")));
        assert!(panicked.is_err());
        assert!(data.is_poisoned());
        assert_eq!(*read(&data), 2);
        *write(&data) = 3;
        assert_eq!(*read(&data), 3);
    }

    #[test]
    fn waits_recover_a_poisoned_guard_after_notification() {
        enum Wait {
            Plain,
            While,
            TimedWhile,
        }

        for kind in [Wait::Plain, Wait::While, Wait::TimedWhile] {
            let pair = Arc::new((poisoned_mutex(), Condvar::new()));
            let mut guard = lock(&pair.0);
            let other = Arc::clone(&pair);
            let notifier = crate::blocks::thread_start::spawn_named("notify", move || {
                *lock(&other.0) = 8;
                other.1.notify_one();
            })
            .expect("start notifier");
            while *guard == 7 {
                guard = match kind {
                    Wait::Plain => wait(&pair.1, guard),
                    Wait::While => wait_while(&pair.1, guard, |value| *value == 7),
                    Wait::TimedWhile => {
                        wait_timeout_while(&pair.1, guard, Duration::from_secs(10), |value| {
                            *value == 7
                        })
                        .0
                    }
                };
            }
            assert_eq!(*guard, 8);
            drop(guard);
            notifier.join().expect("notify");
        }
    }

    #[test]
    fn timed_waits_recover_a_poisoned_guard_and_timeout() {
        let mutex = poisoned_mutex();
        let cv = Condvar::new();
        let (guard, result) = wait_timeout(&cv, lock(&mutex), Duration::ZERO);
        assert_eq!(*guard, 7);
        assert!(result.timed_out());
        let (guard, result) = wait_timeout_while(&cv, guard, Duration::ZERO, |_| true);
        assert_eq!(*guard, 7);
        assert!(result.timed_out());
    }
}
