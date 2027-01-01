//! "Designs that work here": the designs of the whole library ("Mine" first, then the catalog)
//! whose stored RI range holds the shown material's index.
//!
//! The ranges are stored in the vault, filled by the editor's worker for the open design and by
//! the Compute RI Ranges batch (`gui::batch::ri_range`), and the vault says which of them hold an
//! index. A design is judged by the low bound alone while `HIGH_BOUND_CALIBRATED` is false, by
//! both bounds once it is true. Every row says it is an estimate.
//!
//! [`ask`] is called for the material on the details page. It reads on a worker of its own, and
//! [`land`] copies the answer of the newest question into `MaterialReferenceModel`.

use super::Host;
use crate::gui::{
    latest_worker::LatestWorker,
    model_sync::sync_rows,
    vault_desk::{self, Vault},
};
use crate::{DesignRow, DesignsState, MaterialReferenceModel, MaterialReferenceWindow};
use pleochroma_editor::ri_range::{
    HIGH_BOUND_CALIBRATED, RiSource, RiStatement, THRESHOLD_VERSION, range_text,
};
use pleochroma_vault::{
    db::sqlite::{Database, RangeQuery},
    model::ri_range::StoredRiRange,
};
use slint::{ComponentHandle as _, Weak};
use std::{cell::Cell, fmt::Display};
use tracing::warn;

/// How many designs the section lists before it says "and N more".
const MAX_ROWS: usize = 50;

/// Slack for comparing indices that went through floating-point arithmetic.
const EPS: f64 = 1e-9;

/// One listed design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    /// The library entry id.
    pub(super) id: i64,
    /// The design's title.
    pub(super) title: String,
    /// "RI 1.63 and up (estimate)".
    pub(super) range: String,
}

/// The section's content.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DesignList {
    /// What to show.
    pub(super) state: DesignsState,
    /// At most [`MAX_ROWS`] designs.
    pub(super) entries: Vec<Entry>,
    /// How many more designs work than are listed.
    pub(super) more: usize,
}

impl DesignList {
    /// A section without rows.
    const fn empty(state: DesignsState) -> Self {
        Self {
            state,
            entries: Vec::new(),
            more: 0,
        }
    }
}

/// How a stored range prints: "RI 1.63 and up (estimate)", with the high end only when
/// `calibrated`.
fn range_line(stored: &StoredRiRange, low: f64, calibrated: bool) -> String {
    let statement = RiStatement {
        low,
        high: if calibrated { stored.n_high } else { None },
        source: RiSource::Estimate,
    };
    format!("RI {} (estimate)", range_text(&statement))
}

/// The designs of the library that work in a material of index `n`, compared at the hundredth
/// as `RiRange::contains_as` does.
fn list_from(db: &Database, n: f64) -> anyhow::Result<DesignList> {
    let n = (n * 100.0).round() / 100.0;
    let found = db.library_ranges_holding(&RangeQuery {
        threshold_version: i64::from(THRESHOLD_VERSION),
        at_most: n + EPS,
        at_least: HIGH_BOUND_CALIBRATED.then_some(n - EPS),
        limit: MAX_ROWS,
    })?;
    if !found.any_computed {
        return Ok(DesignList::empty(DesignsState::NoneComputed));
    }
    let entries: Vec<_> = found
        .first
        .into_iter()
        .filter_map(|(id, title, stored)| {
            Some(Entry {
                id,
                title,
                range: range_line(&stored, stored.n_low?, HIGH_BOUND_CALIBRATED),
            })
        })
        .collect();
    if entries.is_empty() {
        return Ok(DesignList::empty(DesignsState::NoneWork));
    }
    let more = found.total.saturating_sub(entries.len());
    Ok(DesignList {
        state: DesignsState::List,
        entries,
        more,
    })
}

/// One question for the range worker.
struct Ask {
    /// Which question this is; only the answer of the newest one is shown.
    number: u64,
    /// The material's refractive index.
    index: f64,
    /// The library the worker reads.
    vault: Vault,
}

/// The section's worker and the number of the newest question, one for each window.
pub(super) struct Designs {
    worker: LatestWorker<Ask>,
    pub(super) asked: Cell<u64>,
    /// The bits of the index the card is about.
    pub(super) shown_for: Cell<Option<u64>>,
}

/// Whether the card says that it looks before the answer arrives: nothing was shown yet, or
/// another index is asked for. The same material keeps its rows until the answer is there.
#[must_use]
pub(super) const fn shows_waiting(shown_for: Option<u64>, index: f64) -> bool {
    match shown_for {
        Some(bits) => bits != index.to_bits(),
        None => true,
    }
}

impl Designs {
    /// A worker whose answers land in `window`.
    pub(super) fn new(window: Weak<MaterialReferenceWindow>) -> Self {
        let post = move |number: u64, answer: Result<DesignList, String>| {
            let _ = window.upgrade_in_event_loop(move |window| {
                if let Some(host) = super::host() {
                    land(&window, host.designs.asked.get(), number, answer);
                }
            });
        };
        Self {
            worker: range_worker(list_from, post),
            asked: Cell::new(0),
            shown_for: Cell::new(None),
        }
    }
}

/// The worker that reads the list: it keeps only the newest question and posts the answer of
/// every question it starts, a stopped read included.
fn range_worker(
    read: impl Fn(&Database, f64) -> anyhow::Result<DesignList> + Send + 'static,
    post: impl Fn(u64, Result<DesignList, String>) + Send + Clone + 'static,
) -> LatestWorker<Ask> {
    let failed = post.clone();
    LatestWorker::new(
        "material-reference-designs",
        |ask: &Ask| ask.number,
        move |ask: Ask, _| {
            let answer = ask.vault.read(|db| read(db, ask.index));
            post(ask.number, answer.map_err(|error| format!("{error:#}")));
        },
        move |number, text: &str| failed(number, Err(text.to_owned())),
    )
}

/// Copies `list` into the section of `window`.
fn push_list(window: &MaterialReferenceWindow, list: &DesignList) {
    let rows: Vec<DesignRow> = list
        .entries
        .iter()
        .filter_map(|entry| {
            Some(DesignRow {
                id: i32::try_from(entry.id).ok()?,
                title: entry.title.as_str().into(),
                range: entry.range.as_str().into(),
            })
        })
        .collect();
    let model = window.global::<MaterialReferenceModel>();
    // By id, so that a row that has the keyboard keeps it.
    sync_rows(
        &model.get_design_rows(),
        rows,
        |row| row.id,
        |new| model.set_design_rows(new),
    );
    model.set_design_more(i32::try_from(list.more).unwrap_or(i32::MAX));
    model.set_design_state(list.state);
}

/// Says that the ranges could not be read, and logs why.
fn fail(window: &MaterialReferenceWindow, cause: &dyn Display) {
    warn!("Could not read the stored RI ranges: {cause}");
    push_list(window, &DesignList::empty(DesignsState::ReadFailed));
}

/// Shows the answer to question `number`, unless a newer one (`asked`) was put since.
pub(super) fn land(
    window: &MaterialReferenceWindow,
    asked: u64,
    number: u64,
    answer: Result<DesignList, String>,
) {
    if number != asked {
        return;
    }
    match answer {
        Ok(list) => push_list(window, &list),
        Err(text) => fail(window, &text),
    }
}

/// Fills the section of the host's window for a material of refractive index `index`: at once
/// when there is nothing to read, else when the worker has answered. A new index shows the
/// waiting line meanwhile.
pub(super) fn ask(host: &Host, index: Option<f64>) {
    let designs = &host.designs;
    let number = designs.asked.get().wrapping_add(1);
    designs.asked.set(number);
    let Some(index) = index else {
        designs.shown_for.set(None);
        push_list(&host.window, &DesignList::empty(DesignsState::NoneComputed));
        return;
    };
    if shows_waiting(designs.shown_for.get(), index) {
        push_list(&host.window, &DesignList::empty(DesignsState::Looking));
    }
    designs.shown_for.set(Some(index.to_bits()));
    let Some(vault) = vault_desk::vault() else {
        fail(&host.window, &"no vault is available");
        return;
    };
    let question = Ask {
        number,
        index,
        vault,
    };
    if let Err(refused) = designs.worker.submit(question) {
        fail(&host.window, &refused.error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    const WAIT: Duration = Duration::from_secs(10);

    fn stored(entry_id: i64, n_low: Option<f64>, n_high: Option<f64>) -> StoredRiRange {
        StoredRiRange {
            entry_id,
            planes_hash: 0,
            threshold_version: i64::from(THRESHOLD_VERSION),
            n_low,
            n_high,
            n0_e4: None,
        }
    }

    /// A library in `dir` with one design for each pair of bounds.
    fn library(dir: &std::path::Path, bounds: &[(Option<f64>, Option<f64>)]) -> Database {
        let path = dir.join("library.sqlite");
        let library = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        for (i, &(low, high)) in bounds.iter().enumerate() {
            let entry_id = library
                .save_diagram_entry(
                    &pleochroma_vault::model::entry::FacetingDiagramEntry {
                        title: format!("Design {i:03}"),
                        url: format!("local://{i}.asc"),
                        design_id: String::new(),
                    },
                    "local-import",
                )
                .expect("the entry saves");
            library
                .put_ri_range(&stored(entry_id, low, high))
                .expect("the range saves");
        }
        library
    }

    fn listed(bounds: &[(Option<f64>, Option<f64>)], n: f64) -> DesignList {
        let dir = tempfile::tempdir().expect("a temporary folder");
        list_from(&library(dir.path(), bounds), n).expect("the list is read")
    }

    fn list_of(title: &str) -> DesignList {
        DesignList {
            state: DesignsState::List,
            entries: vec![Entry {
                id: 1,
                title: title.to_owned(),
                range: "RI 1.50 and up (estimate)".to_owned(),
            }],
            more: 2,
        }
    }

    #[test]
    fn the_list_says_what_was_found() {
        let nothing = listed(&[], 1.768);
        assert_eq!(nothing, DesignList::empty(DesignsState::NoneComputed));
        let too_high = listed(&[(Some(2.10), None)], 1.54);
        assert_eq!(too_high, DesignList::empty(DesignsState::NoneWork));
        let open = listed(&[(Some(1.63), None)], 1.768);
        assert_eq!(open.state, DesignsState::List);
        assert_eq!(open.entries[0].range, "RI 1.63 and up (estimate)");
        // Compared at the hundredth: 1.768 passes a low bound of 1.77, 1.764 does not.
        let edge = [(Some(1.77), None)];
        assert_eq!(listed(&edge, 1.768).state, DesignsState::List);
        assert_eq!(listed(&edge, 1.764).state, DesignsState::NoneWork);
        assert_eq!(
            listed(&[(None, None)], 1.768).state,
            DesignsState::NoneWork
        );

        let over = listed(&[(Some(1.5), None); MAX_ROWS + 3], 1.768);
        assert_eq!((over.entries.len(), over.more), (MAX_ROWS, 3));
        let exactly = listed(&[(Some(1.5), None); MAX_ROWS], 1.768);
        assert_eq!((exactly.entries.len(), exactly.more), (MAX_ROWS, 0));

        let both = listed(&[(Some(1.50), Some(1.80))], 1.768);
        let line = range_line(
            &stored(1, Some(1.50), Some(1.80)),
            1.50,
            HIGH_BOUND_CALIBRATED,
        );
        assert_eq!(both.entries[0].range, line);
        let below = listed(&[(Some(1.50), Some(1.60))], 1.768);
        let expected = if HIGH_BOUND_CALIBRATED {
            DesignsState::NoneWork
        } else {
            DesignsState::List
        };
        assert_eq!(below.state, expected);

        let dir = tempfile::tempdir().expect("a temporary folder");
        assert!(list_from(&library(dir.path(), &[]), f64::NAN).is_err());
    }

    /// The range line prints the high end only when it is calibrated.
    #[test]
    fn a_calibrated_range_line_prints_both_ends() {
        let range = stored(1, Some(1.63), Some(2.31));
        assert_eq!(range_line(&range, 1.63, true), "RI 1.63 to 2.31 (estimate)");
        assert_eq!(range_line(&range, 1.63, false), "RI 1.63 and up (estimate)");
    }

    /// The design library's lock: the list is read through a connection of its own
    /// and does not wait for a holder of the shared lock.
    #[test]
    fn the_ranges_are_read_without_the_library_lock() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("library.sqlite");
        let path = path.to_str().expect("a UTF-8 path");
        let db = Arc::new(Mutex::new(Database::new(Some(path)).expect("opens")));

        // Built before the lock is held: opening a vault takes it once, for the identity.
        let vault = Vault::for_test(Arc::clone(&db), Some(path.to_owned()));
        let found = crate::gui::answer_while_locked(&db, move || {
            vault
                .read(|db| list_from(db, 1.768))
                .map(|list| list.state)
                .map_err(|e| e.to_string())
        });
        assert_eq!(found, Some(Ok(DesignsState::NoneComputed)));
    }

    #[test]
    fn only_the_answer_for_the_shown_material_lands() {
        on_ui_thread(|| {
            let window = MaterialReferenceWindow::new().expect("the window is built");
            let model = window.global::<MaterialReferenceModel>();
            let shown = || -> Vec<String> {
                model
                    .get_design_rows()
                    .iter()
                    .map(|row| row.title.to_string())
                    .collect()
            };
            land(&window, 2, 2, Ok(list_of("Topaz")));
            land(&window, 2, 1, Ok(list_of("Sapphire")));
            assert_eq!(shown(), ["Topaz"]);
            assert_eq!(model.get_design_state(), DesignsState::List);
            assert_eq!(model.get_design_more(), 2);
            land(&window, 3, 3, Err("the read stopped".to_owned()));
            assert_eq!(model.get_design_state(), DesignsState::ReadFailed);
            assert_eq!(model.get_design_rows().row_count(), 0);
            land(&window, 3, 2, Ok(list_of("Sapphire")));
            assert_eq!(model.get_design_state(), DesignsState::ReadFailed);
            assert_eq!(model.get_design_rows().row_count(), 0);
        });
    }

    #[test]
    fn a_second_look_keeps_the_rows_until_the_answer() {
        assert!(shows_waiting(None, 1.768));
        assert!(!shows_waiting(Some(1.768_f64.to_bits()), 1.768));
        assert!(shows_waiting(Some(1.768_f64.to_bits()), 1.62));
        on_ui_thread(|| {
            crate::gui::window_local::release_all();
            let window = MaterialReferenceWindow::new().expect("the window is built");
            let model = window.global::<MaterialReferenceModel>();
            let list = |ids: &[i64]| DesignList {
                state: DesignsState::List,
                entries: ids
                    .iter()
                    .map(|&id| Entry {
                        id,
                        title: format!("Design {id}"),
                        range: "RI 1.50 and up (estimate)".to_owned(),
                    })
                    .collect(),
                more: 0,
            };
            land(&window, 1, 1, Ok(list(&[1, 2, 3])));
            let kept = model.get_design_rows();
            land(&window, 2, 2, Ok(list(&[1, 3, 4])));
            assert_eq!(model.get_design_rows(), kept);
            let ids: Vec<i32> = kept.iter().map(|row| row.id).collect();
            assert_eq!(ids, [1, 3, 4]);

            let host = Host::new(
                MaterialReferenceWindow::new().expect("the window is built"),
                crate::gui::material_reference::session::Session::new(
                    Vec::new(),
                    crate::gui::material_reference::prefs::ViewPrefs::default(),
                ),
            );
            ask(&host, Some(1.768));
            assert_eq!(host.designs.shown_for.get(), Some(1.768_f64.to_bits()));
            ask(&host, None);
            assert_eq!(host.designs.shown_for.get(), None);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_range_worker_answers_every_question_it_keeps() {
        let (entered_tx, entered) = mpsc::channel();
        let (open, gate) = mpsc::channel::<()>();
        let (answer_tx, answers) = mpsc::channel();
        let worker = range_worker(
            move |_: &Database, index: f64| {
                entered_tx.send(index).expect("the test listens");
                gate.recv_timeout(WAIT).expect("the gate opens");
                assert!(index < 9.0, "the read of 9.0 stops");
                Ok(list_of(&format!("{index}")))
            },
            move |number, answer: Result<DesignList, String>| {
                answer_tx.send((number, answer)).expect("the test listens");
            },
        );
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("opens"),
        ));
        // One vault for all questions: opening one takes the library lock, which a read of
        // this vault holds while it waits at the gate.
        let vault = Vault::for_test(Arc::clone(&db), None);
        let question = |number: u64, index: f64| Ask {
            number,
            index,
            vault: vault.clone(),
        };
        let next = || answers.recv_timeout(WAIT).expect("an answer");

        worker.submit(question(1, 1.7)).expect("the worker starts");
        entered.recv_timeout(WAIT).expect("the first read begins");
        worker.submit(question(2, 1.8)).expect("a question waits");
        worker.submit(question(3, 1.6)).expect("a question waits");
        open.send(()).expect("the first read ends");
        open.send(()).expect("the second read ends");
        assert_eq!(next(), (1, Ok(list_of("1.7"))));
        assert_eq!(next(), (3, Ok(list_of("1.6"))));

        open.send(()).expect("the gate is open");
        worker.submit(question(4, 9.0)).expect("a question waits");
        let (number, answer) = next();
        assert_eq!(number, 4);
        assert!(answer.is_err(), "{answer:?}");
    }
}
