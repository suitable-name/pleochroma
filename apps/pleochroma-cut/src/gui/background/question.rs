//! "Is the answer still wanted?": one counter for each place that asks.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// The questions of one place. A newer [`Question::ask`] makes the older ones unwanted.
///
/// A copy shares the counter. The counter says nothing about the row or the design that was
/// asked about: the place compares that itself when the answer lands.
#[derive(Clone, Debug, Default)]
pub struct Question(Arc<AtomicU64>);

/// One question that was asked. It can be looked at on any thread.
#[derive(Clone, Debug)]
pub struct Asked {
    newest: Arc<AtomicU64>,
    number: u64,
}

impl Question {
    /// A new question, which makes every earlier one unwanted.
    pub fn ask(&self) -> Asked {
        let number = self.0.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        Asked {
            newest: Arc::clone(&self.0),
            number,
        }
    }

    /// The newest question, for work that belongs to it: nothing is counted up.
    #[cfg(test)]
    pub fn current(&self) -> Asked {
        Asked {
            newest: Arc::clone(&self.0),
            number: self.0.load(Ordering::Acquire),
        }
    }

    /// No question asked so far is wanted any more.
    pub fn withdraw(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

impl Asked {
    /// The question's sequence number for tests that distinguish one request from several.
    #[cfg(test)]
    #[must_use]
    pub const fn number(&self) -> u64 {
        self.number
    }

    /// A question that stays wanted.
    #[must_use]
    pub fn always() -> Self {
        Question::default().ask()
    }

    /// Whether nothing newer was asked and nothing was withdrawn since.
    #[must_use]
    pub fn still_wanted(&self) -> bool {
        self.newest.load(Ordering::Acquire) == self.number
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Question};
    use std::thread;

    /// Whether `asked` is wanted as another thread sees it.
    fn wanted_elsewhere(asked: &Asked) -> bool {
        let asked = asked.clone();
        thread::spawn(move || asked.still_wanted())
            .join()
            .expect("the thread ends")
    }

    /// Pins: only the newest question is wanted, on every thread.
    #[test]
    fn a_newer_question_and_a_withdrawal_make_the_older_one_unwanted() {
        let question = Question::default();
        assert!(Asked::always().still_wanted());
        let first = question.ask();
        assert!(first.still_wanted());

        let twin = question.clone();
        let second = thread::spawn(move || twin.ask())
            .join()
            .expect("the thread ends");
        assert!(!first.still_wanted());
        assert!(second.still_wanted());
        assert!(wanted_elsewhere(&second));

        let current = question.current();
        assert!(current.still_wanted());
        assert!(second.still_wanted(), "looking counts nothing up");

        question.withdraw();
        assert!(!first.still_wanted());
        assert!(!second.still_wanted());
        assert!(!current.still_wanted());
        assert!(!wanted_elsewhere(&second));
        assert!(Asked::always().still_wanted());
    }
}
