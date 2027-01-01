//! What Restart does to a frame folder, and when the frames of older generations go.

use super::*;
use crate::gui::render_jobs::execute::restart_video_output;

/// The receipt beside the frame at `frame`.
fn receipt_of(frame: &Path) -> PathBuf {
    let name = frame.file_name().unwrap().to_string_lossy();
    frame.with_file_name(format!(".{name}.record.json"))
}

/// Runs `job` until it has saved one frame.
fn save_one_frame(job: &RenderJobFile, ctx: &ExecContext) {
    let cancel = AtomicBool::new(false);
    let mut recorder = Recorder::cancelling_after(1, &cancel);
    let outcome = execute_job(job, ctx, &cancel, &mut recorder);
    assert_eq!(
        outcome,
        JobOutcome::Stopped {
            frames_done: Some(1)
        }
    );
}

/// Records the notes of a run and stops it after its first saved frame.
struct NotesThenStop<'a> {
    notes: Vec<String>,
    cancel: &'a AtomicBool,
}

impl JobSink for NotesThenStop<'_> {
    fn progress(&mut self, progress: &JobProgress) {
        self.notes.extend(progress.note.clone());
    }

    fn frame_finished(&mut self, _: u32, _: u32) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// One Restart of a video whose overlay curves are of an older model opens one generation,
/// and the next run fills it.
#[test]
fn a_restarted_video_with_old_curves_uses_the_generation_of_the_restart() {
    let dir = test_dir("restart_old_curves");
    let job = overlay_video(&dir, 1);
    let ctx = context(&dir);
    save_one_frame(&job, &ctx);
    let first = frames::frame_path(&dir, 0, 3);
    assert!(first.is_file());

    drop(restart_video_output(&job.token, &dir).unwrap());
    save_one_frame(&job, &ctx);

    let mut folders: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("frames-generation-"))
        .collect();
    folders.sort();
    assert_eq!(folders, ["frames-generation-1"]);
    assert!(frames::frame_path(&dir.join("frames-generation-1"), 0, 3).is_file());
    assert!(!first.exists());
    assert!(!receipt_of(&first).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run asked to restart draws every frame again and removes the frames it replaces.
#[test]
fn a_run_with_restart_starts_without_the_old_frames() {
    let dir = test_dir("run_restart");
    let job = video_job(&dir, true);
    let run = |restart_frames| {
        let ctx = ExecContext {
            restart_frames,
            ..context(&dir)
        };
        let mut recorder = Recorder::new();
        let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut recorder);
        assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
        recorder.finished.len()
    };
    assert_eq!(run(false), 3);
    assert_eq!(run(false), 0);
    assert_eq!(run(true), 3);
    let generation = dir.join("frames-generation-1");
    for index in 0..3 {
        assert!(frames::frame_path(&generation, index, 3).is_file(), "{index}");
        assert!(!frames::frame_path(&dir, index, 3).exists(), "{index}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The older frames go only once the scene is loaded: a run that cannot start removes nothing.
#[test]
fn a_run_that_cannot_start_removes_nothing() {
    let dir = test_dir("cannot_start");
    let job = video_job(&dir, true);
    save_one_frame(&job, &context(&dir));
    let first = frames::frame_path(&dir, 0, 3);

    let missing = hdr_job(&dir.join("missing.hdr"), &[7; 32]);
    let mut copy = job.clone();
    copy.scene.environment = missing.scene.environment;
    copy.hdr = missing.hdr;
    copy.format = pleochroma_render_jobs::format_for(&copy);
    let restart = ExecContext {
        restart_frames: true,
        ..context(&dir)
    };
    let outcome = execute_job(
        &copy,
        &restart,
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    assert!(first.is_file());
    assert!(receipt_of(&first).is_file());

    let cancel = AtomicBool::new(false);
    let mut sink = NotesThenStop {
        notes: Vec::new(),
        cancel: &cancel,
    };
    let outcome = execute_job(&job, &context(&dir), &cancel, &mut sink);
    assert_eq!(
        outcome,
        JobOutcome::Stopped {
            frames_done: Some(1)
        }
    );
    let removing = sink
        .notes
        .iter()
        .filter(|note| *note == "Removing this video's earlier frames")
        .count();
    assert_eq!(removing, 1, "{:?}", sink.notes);
    assert!(!first.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
