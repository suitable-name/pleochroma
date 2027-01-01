//! The Jobs window's Compute menu: sets where the waiting, paused and failed jobs compute.
//!
//! It stores the choice only and never changes a job's state: a failed job stays failed until
//! the person resumes it. Each row is written through the vault's guarded update, which
//! writes only while the row still has the state, `frames_done` and `revision` it was read with.
//! The toast counts what was skipped, by reason, and says why the first job was refused.

use super::{
    super::{
        convert::job_state,
        rows::compute_words,
        tray_notice::{TrayDrop, job_named, summary, with_notice},
    },
    CLAIMS_AT_ONCE, claim_job,
    ownership::JobClaim,
    unix_now,
};
use crate::gui::messages::MessageKind;
use pleochroma_render_jobs::{ComputeChoice, codec, edit::JobEdit, state::JobState};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, UpdatedJob},
    model::render_job::RenderJobMeta,
};

/// What a bulk change did, job by job.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BulkOutcome {
    /// Jobs that were written with the new choice.
    pub written: Vec<i64>,
    /// Jobs that already had the choice (nothing to write).
    pub already: usize,
    /// Jobs skipped because they had started.
    pub had_started: usize,
    /// Jobs another window uses.
    pub held: usize,
    /// Jobs whose row changed meanwhile.
    pub conflicts: usize,
    /// Jobs that could not be changed.
    pub refused: usize,
    /// The first refused job and why, as a sentence.
    pub first_refusal: Option<String>,
    /// Each written job that was stored with a tray option its lighting does not take: its
    /// label and the options.
    pub(in super::super) switched_off: Vec<(String, TrayDrop)>,
}

impl BulkOutcome {
    /// The number of jobs that now have the choice.
    #[must_use]
    pub const fn set(&self) -> usize {
        self.written.len() + self.already
    }
}

/// How one job is to be written.
enum Prepared {
    /// Claimed, read, edited and encoded: ready for the group's write.
    Write(Box<Pending>),
    Already,
    Started,
    /// Another window holds its claim.
    Held,
    Conflict,
}

/// A job that waits for the write of its group. Its claim is held until then.
struct Pending {
    claim: JobClaim,
    id: i64,
    expected: ExpectedRow,
    job: UpdatedJob,
    /// The job's label and what the write leaves out of it, if anything.
    notice: Option<(String, TrayDrop)>,
}

/// The compute choice of the Slint menu: 0 Local Only, 1 Remote Only, 2 Local + Remote.
#[must_use]
pub const fn choice_of_index(index: i32) -> Option<ComputeChoice> {
    match index {
        0 => Some(ComputeChoice::Local),
        1 => Some(ComputeChoice::Remote),
        2 => Some(ComputeChoice::Both),
        _ => None,
    }
}

/// Whether a job in `state` is covered by the bulk change: waiting, paused or failed.
const fn covered(state: JobState) -> bool {
    matches!(
        state,
        JobState::Queued | JobState::Paused | JobState::Failed
    )
}

/// Makes `choice` of job `meta.job_id` ready to be written. `Err` carries why it cannot be, as
/// a sentence for the cutter.
fn prepare_compute(
    db: &Database,
    meta: &RenderJobMeta,
    choice: ComputeChoice,
) -> Result<Prepared, String> {
    let Some(claim) = claim_job(db, meta.job_id).map_err(|error| error.to_string())? else {
        // A run holds its claim too; only its row says that it renders.
        let running = db
            .get_render_job(meta.job_id)
            .map_err(|error| error.to_string())?
            .is_some_and(|row| {
                row.meta.state == pleochroma_vault::db::sqlite::RenderJobState::Running
            });
        return Ok(if running {
            Prepared::Started
        } else {
            Prepared::Held
        });
    };
    let row = db
        .get_render_job(meta.job_id)
        .map_err(|error| error.to_string())?;
    let Some(row) = row else {
        // Deleted since the list was read.
        return Ok(Prepared::Conflict);
    };
    if row.meta.state == pleochroma_vault::db::sqlite::RenderJobState::Running {
        return Ok(Prepared::Started);
    }
    let expected = ExpectedRow::from_meta(meta);
    if !covered(job_state(row.meta.state)) || ExpectedRow::from_meta(&row.meta) != expected {
        return Ok(Prepared::Conflict);
    }
    let (job, notes) =
        codec::from_text_with_notes(&row.snapshot).map_err(|error| error.to_string())?;
    if job.compute.target == choice {
        return Ok(Prepared::Already);
    }
    let edit = JobEdit {
        target: Some(choice),
        ..JobEdit::default()
    };
    let edited = edit.apply(&job).map_err(|refusal| refusal.to_string())?;
    let snapshot = codec::to_text(&edited).map_err(|error| error.to_string())?;
    let updated = UpdatedJob {
        label: row.meta.label.clone(),
        summary: row.meta.summary.clone(),
        output_path: row.meta.output_path.clone(),
        frames_total: row.meta.frames_total,
        snapshot_version: edited.format,
        snapshot,
        new_state: None,
        reset_progress: false,
    };
    Ok(Prepared::Write(Box::new(Pending {
        claim,
        id: meta.job_id,
        expected,
        job: updated,
        notice: TrayDrop::of(notes).map(|dropped| (row.meta.label.clone(), dropped)),
    })))
}

/// Keeps the first job that could not be changed, with why.
fn keep_refusal(outcome: &mut BulkOutcome, label: &str, why: &str) {
    if outcome.first_refusal.is_some() {
        return;
    }
    let stop = if why.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    outcome.first_refusal = Some(format!("Job \"{label}\": {why}{stop}"));
}

/// Writes a group in one transaction, while its claims are held.
fn write_group(db: &Database, group: Vec<Pending>, outcome: &mut BulkOutcome) {
    if group.is_empty() {
        return;
    }
    let mut claims = Vec::with_capacity(group.len());
    let mut rows = Vec::with_capacity(group.len());
    let mut notices = Vec::with_capacity(group.len());
    for pending in group {
        claims.push(pending.claim);
        rows.push((pending.id, pending.expected, pending.job));
        notices.push(pending.notice);
    }
    match db.update_render_jobs_at(&rows, unix_now()) {
        Ok(answers) => {
            for (((id, ..), wrote), notice) in rows.iter().zip(answers).zip(notices) {
                if wrote {
                    outcome.written.push(*id);
                    outcome.switched_off.extend(notice);
                } else {
                    outcome.conflicts += 1;
                }
            }
        }
        Err(error) => {
            tracing::warn!(
                "The compute choice of {} render job(s) was not stored: {error:#}",
                rows.len()
            );
            outcome.refused += rows.len();
            if let Some((.., job)) = rows.first() {
                keep_refusal(outcome, &job.label, &format!("{error:#}"));
            }
        }
    }
    drop(claims);
}

/// Sets `choice` on every waiting, paused and failed job of `metas`. `running` is the job that
/// renders now, if any; it is never touched.
pub fn apply_bulk_compute(
    db: &Database,
    metas: &[RenderJobMeta],
    choice: ComputeChoice,
    running: Option<i64>,
) -> BulkOutcome {
    let mut outcome = BulkOutcome::default();
    let chosen: Vec<&RenderJobMeta> = metas
        .iter()
        .filter(|meta| covered(job_state(meta.state)))
        .collect();
    // Every claim is an open file, so a group at a time.
    for group in chosen.chunks(CLAIMS_AT_ONCE) {
        let mut pending = Vec::with_capacity(group.len());
        for meta in group {
            if running == Some(meta.job_id) {
                outcome.had_started += 1;
                continue;
            }
            match prepare_compute(db, meta, choice) {
                Ok(Prepared::Write(job)) => pending.push(*job),
                Ok(Prepared::Already) => outcome.already += 1,
                Ok(Prepared::Started) => outcome.had_started += 1,
                Ok(Prepared::Held) => outcome.held += 1,
                Ok(Prepared::Conflict) => outcome.conflicts += 1,
                Err(error) => {
                    tracing::warn!(
                        "The compute choice of render job {} was not stored: {error}",
                        meta.job_id
                    );
                    outcome.refused += 1;
                    keep_refusal(&mut outcome, &meta.label, &error);
                }
            }
        }
        write_group(db, pending, &mut outcome);
    }
    outcome
}

/// "1 job" or "5 jobs".
fn jobs(count: usize) -> String {
    if count == 1 {
        "1 job".to_string()
    } else {
        format!("{count} jobs")
    }
}

/// The toast of a bulk change: what was set, every count that was skipped, the first refusal
/// and what was switched off in the written jobs.
#[must_use]
pub fn bulk_message(choice: ComputeChoice, outcome: &BulkOutcome) -> String {
    let mut parts = Vec::new();
    if outcome.set() > 0 {
        parts.push(format!(
            "{} set to {}",
            jobs(outcome.set()),
            compute_words(choice)
        ));
    }
    match outcome.had_started {
        0 => {}
        1 => parts.push("1 job had started".to_string()),
        n => parts.push(format!("{n} jobs had started")),
    }
    match outcome.held {
        0 => {}
        1 => parts.push("1 job is in use in another window".to_string()),
        n => parts.push(format!("{n} jobs are in use in another window")),
    }
    match outcome.conflicts {
        0 => {}
        1 => parts.push("1 job changed meanwhile".to_string()),
        n => parts.push(format!("{n} jobs changed meanwhile")),
    }
    match outcome.refused {
        0 => {}
        1 => parts.push("1 job could not be changed".to_string()),
        n => parts.push(format!("{n} jobs could not be changed")),
    }
    if parts.is_empty() {
        return "There are no waiting, paused or failed jobs.".to_string();
    }
    let counts = format!("{}.", parts.join("; "));
    let told = with_notice(counts, outcome.first_refusal.as_deref());
    let notice = summary(&outcome.switched_off, job_named, |n| format!("{n} jobs"));
    with_notice(told, notice.as_deref())
}

/// The kind of the toast of a bulk change: a warning when a job kept what it had for another
/// reason than having started, or lost an option.
#[must_use]
pub const fn bulk_kind(outcome: &BulkOutcome) -> MessageKind {
    if outcome.held + outcome.conflicts + outcome.refused > 0 || !outcome.switched_off.is_empty() {
        MessageKind::Warning
    } else if outcome.set() > 0 && outcome.had_started == 0 {
        MessageKind::Success
    } else {
        MessageKind::Info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_test_support::markdown::Page;

    #[test]
    fn several_written_jobs_that_lost_an_option_give_one_sentence() {
        let notes = codec::ReadNotes {
            shadow_dropped: true,
            reflection_dropped: false,
        };
        let dropped = TrayDrop::of(notes).expect("an option is off");
        let outcome = BulkOutcome {
            written: vec![1, 2, 3],
            switched_off: ["a", "b", "c"]
                .map(|label| (label.to_owned(), dropped))
                .to_vec(),
            ..BulkOutcome::default()
        };
        let message = bulk_message(ComputeChoice::Both, &outcome);
        assert_eq!(
            message,
            "3 jobs set to Local + Remote. Stone Shadow was switched off in 3 jobs: the Grading \
             tray does not take it."
        );
        assert_eq!(message.matches("Stone Shadow").count(), 1);
        // An option switched off is a warning by itself: no job here was skipped.
        assert_eq!(bulk_kind(&outcome), MessageKind::Warning);
    }

    #[test]
    fn the_menu_index_names_a_choice() {
        assert_eq!(choice_of_index(0), Some(ComputeChoice::Local));
        assert_eq!(choice_of_index(1), Some(ComputeChoice::Remote));
        assert_eq!(choice_of_index(2), Some(ComputeChoice::Both));
        assert_eq!(choice_of_index(3), None);
        assert_eq!(choice_of_index(-1), None);
    }

    fn check(choice: ComputeChoice, outcome: &BulkOutcome, text: &str, kind: MessageKind) {
        assert_eq!(bulk_message(choice, outcome), text);
        assert_eq!(bulk_kind(outcome), kind, "{text}");
    }

    /// Five jobs have the choice and one had started.
    fn five_set_one_started() -> BulkOutcome {
        BulkOutcome {
            written: vec![1, 2, 3, 4],
            already: 1,
            had_started: 1,
            ..BulkOutcome::default()
        }
    }

    /// An outcome with `written` jobs written and these numbers of skipped ones.
    fn counted(written: i64, had_started: usize, held: usize, conflicts: usize) -> BulkOutcome {
        BulkOutcome {
            written: (0..written).collect(),
            had_started,
            held,
            conflicts,
            ..BulkOutcome::default()
        }
    }

    /// `outcome` with `count` refused jobs, the first one a damaged job "b".
    fn with_damaged(outcome: BulkOutcome, count: usize) -> BulkOutcome {
        BulkOutcome {
            refused: count,
            first_refusal: Some("Job \"b\": The job file is damaged.".to_owned()),
            ..outcome
        }
    }

    #[test]
    fn the_toast_counts_what_was_set_and_what_was_skipped() {
        use ComputeChoice::{Both, Local, Remote};
        use MessageKind::{Info, Success, Warning};
        check(
            Both,
            &five_set_one_started(),
            "5 jobs set to Local + Remote; 1 job had started.",
            Info,
        );
        check(
            Remote,
            &with_damaged(counted(1, 3, 0, 0), 2),
            "1 job set to Remote Only; 3 jobs had started; 2 jobs could not be changed. Job \"b\": The job file is damaged.",
            Warning,
        );
        let started_and_changed = "1 job had started; 2 jobs changed meanwhile.";
        check(Local, &counted(0, 1, 0, 2), started_and_changed, Warning);
        let one_held = "1 job is in use in another window.";
        check(Local, &counted(0, 0, 1, 0), one_held, Warning);
        let two_held = "2 jobs are in use in another window; 1 job changed meanwhile.";
        check(Local, &counted(0, 0, 2, 1), two_held, Warning);

        let notes = codec::ReadNotes {
            shadow_dropped: true,
            reflection_dropped: false,
        };
        let dropped = TrayDrop::of(notes).expect("an option is off");
        let mut both_sentences = with_damaged(counted(1, 0, 0, 0), 1);
        both_sentences.switched_off = vec![("a".to_owned(), dropped)];
        check(
            Local,
            &both_sentences,
            "1 job set to Local Only; 1 job could not be changed. Job \"b\": The job file is damaged. Stone Shadow was switched off in job \"a\": the Grading tray does not take it.",
            Warning,
        );

        let set = "2 jobs set to Local Only.";
        check(Local, &counted(2, 0, 0, 0), set, Success);
        let already = BulkOutcome {
            already: 2,
            ..BulkOutcome::default()
        };
        check(Local, &already, set, Success);
        let nothing = "There are no waiting, paused or failed jobs.";
        check(Local, &BulkOutcome::default(), nothing, Info);
    }

    #[test]
    fn the_manual_tells_how_skipped_jobs_are_counted() {
        let topic = Page::topic("23-render-jobs#compute-for-many-jobs-at-once");
        let example = bulk_message(ComputeChoice::Both, &five_set_one_started());
        assert!(topic.contains(&example), "{example}");
        assert!(topic.contains(
            "A job that another window uses, or that changed meanwhile, is counted separately and keeps what it had; a job that cannot be changed is named with the reason."
        ));
        assert!(!topic.contains("is counted as \"had started\""));
    }
}
