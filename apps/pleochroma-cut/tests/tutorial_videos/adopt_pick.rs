//! The library design the Adopt Imported Meets recording opens: of the top rows whose imported
//! meets all adopt without a meet landing off its pinned depth, the one in which the lesson's two
//! Adopt clicks switch the most tiers. When no row is that clean, the same choice among the rows
//! whose two Adopt toasts are plain notices.
//!
//! The app's toast after an Adopt is a warning when a meet lands far off the depth its tier was
//! pinned to or has no exact solve, and the recorder abandons a video on any warning toast. A
//! small move only makes the toast a notice, which the recording may show. The check here
//! repeats what the two Adopt clicks of the lesson do, on the data and outside the UI, so nothing
//! of it is seen in the video:
//!
//! 1. the design is built from its library record by the function Load Selected uses;
//! 2. the first pinned tier whose row offers Adopt adopts its meet (the row's Adopt:
//!    `EditorSession::adopt_imported_meet`), and the depths are compared with a solve;
//! 3. every other tier adopts its meet (Adopt All: `EditorSession::adopt_all_imported_meets`),
//!    and the depths are compared again.
//!
//! A row offers Adopt only while another tier of its block stays pinned to a depth, and Adopt
//! All leaves one tier of each block pinned (`pleochroma_editor::adoption`): the design keeps
//! its solve. A design in which the two clicks have nothing to switch cannot be used. Among the
//! designs that can be used, more switched tiers make the better lesson: in a design with one
//! tier in two of its blocks Adopt All switches a single tier.
//!
//! Each comparison is the app's own: `AdoptionBaseline::capture` before the edit,
//! `AdoptionBaseline::report` on a solve after it, and the toast's kind decision
//! (`AdoptionReport::is_notable`, which is what makes the toast a warning). The library is opened
//! read-only.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::harness_support;
use pleochroma_cut_core::{Design, History};
use pleochroma_editor::{
    adoption::{AdoptionBaseline, adoptable},
    session::{ANGLE_NUDGE_COALESCE_WINDOW, EditorSession},
};
use pleochroma_vault::db::sqlite::Database;
use std::path::Path;

/// How many rows from the top of the library list are tried (about 30 ms each).
pub const MAX_ROWS: usize = 200;

/// How many warning toasts of each kind the error and the survey quote.
const QUOTED: usize = 4;

/// The design the recording opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// The library entry id.
    pub id: i32,
    /// The title the library lists.
    pub title: String,
    /// The row of the design among the rows tried, counted from one.
    pub tried: usize,
    /// Whether no meet lands off its pinned depth; `false` when a toast says that one moved a
    /// little (a notice, not a warning).
    pub clean: bool,
    /// How many tiers the lesson's two clicks switch: the row's one and those of Adopt All.
    pub adopted: usize,
}

/// What the two Adopt clicks of the lesson end in on one library row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// The record cannot be read, or no design can be built from it.
    Unreadable,
    /// No pinned tier offers Adopt, or Adopt All has nothing left to switch after the row's
    /// Adopt (only the fixed depth each block keeps): nothing for the lesson to click.
    NothingToClick,
    /// The row's Adopt fails or ends in the warning toast.
    FirstWarns,
    /// Adopt All fails or ends in the warning toast.
    RestWarns,
    /// Neither toast is a warning, and one of them says that a meet lands off its depth.
    Notice,
    /// Neither toast is a warning and no meet lands off its pinned depth.
    Clean,
}

/// What the two clicks end in on one design, and what the warning toast said.
struct Trial {
    outcome: Outcome,
    /// For a warning: the tier the row's Adopt switched with its imported meet, and the
    /// sentence of the toast. Empty otherwise.
    said: String,
    /// How many tiers the two clicks switched, for a design that got through both without a
    /// warning; zero otherwise.
    switched: usize,
}

impl Trial {
    /// An outcome without a warning to quote and without switched tiers to count.
    const fn quiet(outcome: Outcome) -> Self {
        Self {
            outcome,
            said: String::new(),
            switched: 0,
        }
    }

    /// A click that ended in the warning `said`.
    const fn warning(outcome: Outcome, said: String) -> Self {
        Self {
            outcome,
            said,
            switched: 0,
        }
    }
}

/// How many of the rows tried end in each outcome, with the first warnings of each kind as
/// `"title": what the toast said`.
#[derive(Debug, Default)]
struct Tally {
    unreadable: usize,
    nothing_to_click: usize,
    first_warns: usize,
    rest_warns: usize,
    notice: usize,
    clean: usize,
    first_quotes: Vec<String>,
    rest_quotes: Vec<String>,
}

impl Tally {
    fn count(&mut self, title: &str, trial: &Trial) {
        let quotes = match trial.outcome {
            Outcome::Unreadable => {
                self.unreadable += 1;
                return;
            }
            Outcome::NothingToClick => {
                self.nothing_to_click += 1;
                return;
            }
            Outcome::FirstWarns => {
                self.first_warns += 1;
                &mut self.first_quotes
            }
            Outcome::RestWarns => {
                self.rest_warns += 1;
                &mut self.rest_quotes
            }
            Outcome::Notice => {
                self.notice += 1;
                return;
            }
            Outcome::Clean => {
                self.clean += 1;
                return;
            }
        };
        if quotes.len() < QUOTED {
            quotes.push(format!("{title:?}: {}", trial.said));
        }
    }

    /// How the two Adopt clicks end on the `tried` rows, as one sentence for the report of a
    /// debug run.
    fn survey(&self, tried: usize) -> String {
        format!(
            "Adopt on the first {tried} library designs (the row's Adopt, then Adopt All): every \
             adopted meet lands on its pinned depth in {}, a meet moves a little (a notice) in \
             {}, the row's Adopt ends in the warning in {} and Adopt All in {}; {} have nothing \
             for the two clicks to switch and {} could not be read. The first warnings of the \
             row's Adopt: {}. The first warnings of Adopt All: {}",
            self.clean,
            self.notice,
            self.first_warns,
            self.rest_warns,
            self.nothing_to_click,
            self.unreadable,
            quoted(&self.first_quotes),
            quoted(&self.rest_quotes),
        )
    }

    /// Why none of the `tried` rows can be used, for the error.
    fn nothing_usable(&self, tried: usize) -> String {
        format!(
            "none of the first {tried} designs of the library gets through the two Adopt clicks \
             of the lesson without the warning: {} could not be read, {} have no pinned tier \
             that offers Adopt or nothing left for Adopt All after it, {} end the row's Adopt in \
             the warning and {} end Adopt All in it. The first warnings of the row's Adopt (tier, \
             its imported meet, the toast): {}. The first warnings of Adopt All: {}. The lesson \
             needs a design whose adopted meets land on their pinned depths",
            self.unreadable,
            self.nothing_to_click,
            self.first_warns,
            self.rest_warns,
            quoted(&self.first_quotes),
            quoted(&self.rest_quotes),
        )
    }
}

/// The best of `rows` (library entry id and title, in the catalog's own order; at most
/// [`MAX_ROWS`] are tried) for the lesson, read from the library database `database` through a
/// read-only connection, with one sentence on how every row tried fared (for the report of a
/// debug run).
///
/// The best row is a clean one before one whose toasts are plain notices ([`Pick::clean`]), then
/// the one in which the two Adopt clicks switch the most tiers ([`Pick::adopted`]); of equals the
/// earlier row is taken. Every row is tried, so the choice does not depend on where the first
/// usable design happens to stand.
///
/// # Errors
///
/// The library cannot be opened, lists no design, or every row tried ends in a warning or has
/// nothing to adopt (the message counts the rows by the reason).
pub fn best_design(database: &Path, rows: &[(i32, String)]) -> Result<(Pick, String), String> {
    if rows.is_empty() {
        return Err("the library lists no design to open".to_owned());
    }
    let library = open_library(database)?;
    let tried = rows.len().min(MAX_ROWS);
    let mut tally = Tally::default();
    let mut best: Option<Pick> = None;
    for (at, (id, title)) in rows.iter().take(tried).enumerate() {
        let trial = trial_on(&library, *id);
        tally.count(title, &trial);
        let clean = match trial.outcome {
            Outcome::Clean => true,
            Outcome::Notice => false,
            _ => continue,
        };
        let better = best
            .as_ref()
            .is_none_or(|held| (clean, trial.switched) > (held.clean, held.adopted));
        if better {
            best = Some(Pick {
                id: *id,
                title: title.clone(),
                tried: at + 1,
                clean,
                adopted: trial.switched,
            });
        }
    }
    best.map(|pick| (pick, tally.survey(tried)))
        .ok_or_else(|| tally.nothing_usable(tried))
}

/// The library database `database`, opened read-only.
fn open_library(database: &Path) -> Result<Database, String> {
    let text = database
        .to_str()
        .ok_or_else(|| "the library path is not text".to_owned())?;
    Database::open_read_only(text)
        .map_err(|error| format!("cannot open the library read-only: {error:#}"))
}

/// What the two Adopt clicks of the lesson end in on the library design `id`.
fn trial_on(library: &Database, id: i32) -> Trial {
    library
        .get_diagram_full(i64::from(id))
        .ok()
        .flatten()
        .and_then(|record| harness_support::design_from_library_record(&record).ok())
        .map_or_else(|| Trial::quiet(Outcome::Unreadable), trial_of)
}

/// The quotes in one line, or a dash when there is none.
fn quoted(quotes: &[String]) -> String {
    if quotes.is_empty() {
        "-".to_owned()
    } else {
        quotes.join(" | ")
    }
}

/// The row whose Adopt the lesson clicks (`open_routes.rs`): the first tier pinned to a depth
/// whose row offers Adopt.
fn first_adopt_row(design: &Design) -> Option<usize> {
    adoptable(design)
        .into_iter()
        .zip(&design.tiers)
        .position(|(offered, tier)| {
            offered && matches!(tier.constraint, MeetConstraint::ScaleReference(_))
        })
}

/// What the two Adopt clicks of the lesson (one row, then Adopt All) end in on `design`. A design
/// without a pinned tier that offers Adopt, or with nothing left for Adopt All after it, has
/// nothing for the lesson to click.
fn trial_of(design: Design) -> Trial {
    let mut session = EditorSession::with_history(
        design,
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    );
    let Some(row) = first_adopt_row(&session.design) else {
        return Trial::quiet(Outcome::NothingToClick);
    };
    let tier = &session.design.tiers[row];
    let adopted = format!("{} {:?}", tier.name, tier.imported_meet);
    let one = AdoptionBaseline::capture_one(&session.design, row);
    if !matches!(session.adopt_imported_meet(row), Ok(true)) {
        return Trial::warning(
            Outcome::FirstWarns,
            format!("{adopted}: the Adopt was refused"),
        );
    }
    let (first, said) = toast_after(&one, &session.design);
    if first == Toast::Warning {
        return Trial::warning(Outcome::FirstWarns, format!("{adopted}: {said}"));
    }
    let rest = AdoptionBaseline::capture(&session.design, None);
    // Adopt All switches nothing when only the fixed depth each block keeps is left.
    let switched = match session.adopt_all_imported_meets() {
        Ok(count) if count > 0 => count + 1,
        _ => return Trial::quiet(Outcome::NothingToClick),
    };
    let (second, said) = toast_after(&rest, &session.design);
    let outcome = match (first, second) {
        (_, Toast::Warning) => return Trial::warning(Outcome::RestWarns, said),
        (Toast::Quiet, Toast::Quiet) => Outcome::Clean,
        _ => Outcome::Notice,
    };
    Trial {
        outcome,
        said: String::new(),
        switched,
    }
}

/// What the toast after an Adopt says about the pinned depths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toast {
    /// A meet lands far off its pinned depth or has no exact solve, or the design does not
    /// solve: the app warns.
    Warning,
    /// A meet lands a little off its pinned depth: a plain notice that says so.
    Notice,
    /// Every adopted meet lands on its pinned depth.
    Quiet,
}

/// The toast after an Adopt that started from `baseline`, read from a solve of `design` (after
/// the edit) by the app's own kind decision (`AdoptionReport::is_notable`), with the sentence
/// the toast shows (`AdoptionReport::sentence`) and how many adopted tiers have no exact solve.
fn toast_after(baseline: &AdoptionBaseline, design: &Design) -> (Toast, String) {
    let solved = match design.solve() {
        Ok(solved) => solved,
        Err(error) => {
            return (
                Toast::Warning,
                format!("the design has no solve: {error:?}"),
            );
        }
    };
    match baseline.report(design, &solved) {
        Some(report) if report.is_notable() => (
            Toast::Warning,
            format!(
                "{} ({} without an exact solve)",
                report.sentence(),
                report.unsolved
            ),
        ),
        Some(report) if !report.off().is_empty() => (Toast::Notice, report.sentence()),
        _ => (Toast::Quiet, String::new()),
    }
}
