//! What the render queue must hold after each press of Add to Queue on a long tilt video.

/// One press of Add to Queue on a tilt video that is long enough to be confirmed.
#[derive(Debug)]
pub struct AddPress {
    /// The name of the finding when the queue is wrong after this press.
    pub check: &'static str,
    /// The press in words.
    pub what: &'static str,
    /// The jobs added so far.
    pub queued: usize,
}

/// The presses in order; the sweep changes between the third and the fourth.
pub static ADD_PRESSES: [AddPress; 5] = [
    AddPress {
        check: "add-first-press-queues-nothing",
        what: "the first press",
        queued: 0,
    },
    AddPress {
        check: "add-second-press-queues-one-job",
        what: "the second press",
        queued: 1,
    },
    AddPress {
        check: "add-arming-is-spent",
        what: "the third press",
        queued: 1,
    },
    AddPress {
        check: "changed-sweep-asks-again",
        what: "the first press after the sweep changed",
        queued: 1,
    },
    AddPress {
        check: "changed-sweep-queues-on-the-second-press",
        what: "the second press after the sweep changed",
        queued: 2,
    },
];

impl AddPress {
    /// What is wrong when the queue held `before` jobs ahead of the presses and holds `rows` now.
    #[must_use]
    pub fn problem(&self, before: usize, rows: usize) -> Option<String> {
        let expected = before + self.queued;
        (rows != expected).then(|| {
            format!(
                "after {} the queue holds {rows} job(s), {expected} expected",
                self.what
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ADD_PRESSES;

    /// The findings when the queue holds `rows` after the presses.
    fn run(before: usize, rows: [usize; 5]) -> Vec<(&'static str, String)> {
        ADD_PRESSES
            .iter()
            .zip(rows)
            .filter_map(|(press, held)| {
                press
                    .problem(before, held)
                    .map(|text| (press.check, text))
            })
            .collect()
    }

    #[test]
    fn a_press_that_queues_unasked_is_named() {
        for (before, rows) in [(0, [0, 1, 1, 1, 2]), (3, [3, 4, 4, 4, 5])] {
            assert_eq!(run(before, rows), [] as [(&str, String); 0], "{rows:?}");
        }
        for (before, rows, check, text) in [
            (
                0,
                [0, 1, 1, 2, 2],
                "changed-sweep-asks-again",
                "after the first press after the sweep changed the queue holds 2 job(s), 1 expected",
            ),
            (
                0,
                [1, 1, 1, 1, 2],
                "add-first-press-queues-nothing",
                "after the first press the queue holds 1 job(s), 0 expected",
            ),
            (
                0,
                [0, 1, 2, 1, 2],
                "add-arming-is-spent",
                "after the third press the queue holds 2 job(s), 1 expected",
            ),
            (
                2,
                [2, 2, 3, 3, 4],
                "add-second-press-queues-one-job",
                "after the second press the queue holds 2 job(s), 3 expected",
            ),
            (
                2,
                [2, 3, 3, 3, 3],
                "changed-sweep-queues-on-the-second-press",
                "after the second press after the sweep changed the queue holds 3 job(s), 4 expected",
            ),
        ] {
            assert_eq!(run(before, rows), [(check, text.to_owned())], "{rows:?}");
        }
    }
}
