//! Existing done-mark files from before versioned step signatures.

use super::*;
use serde_json::{Value, json};
use std::fs;

// V1 fingerprints of the unsized template at masts 0.67000 and 0.60583.
const PAVILION_V1: &str = "ed2b17dcbf360505";
const CROWN_V1: &str = "6682be720c6ee756";

fn unsized_template() -> AppState {
    let mut state = unsolved_template();
    state.session.design.girdle_diameter_mm = None;
    state
}

fn write_progress(state: &AppState, marks: &Value) -> PathBuf {
    let dir = progress_dir(&state.platform().app_dirs().files);
    fs::create_dir_all(&dir).expect("progress directory");
    let path = dir.join(format!("{}.json", key::progress_keys(state).primary));
    let file = json!({"version": 1, "marks": marks});
    fs::write(&path, file.to_string()).expect("write previous progress");
    path
}

fn read_progress(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read progress")).expect("progress JSON")
}

#[test]
fn upgrade_preserves_other_marks_and_survives_reopen() {
    let mut state = unsized_template();
    solve_now(&mut state);
    let cutting = plan(&state).expect("plan");
    let first = &cutting.steps[0];
    let changed = &cutting.steps[1];
    let current = &cutting.steps[2];
    let crown = cutting
        .steps
        .iter()
        .find(|step| step.tier == TierRef::Flat(CROWN))
        .expect("crown");
    let tick = &crown.indices[0].key;
    let marks = json!({
        (first.key.as_str()): PAVILION_V1,
        (tick.as_str()): CROWN_V1,
        (changed.key.as_str()): CROWN_V1,
        (current.key.as_str()): current.signature,
        "removed": PAVILION_V1,
    });
    let text_path = write_progress(&state, &marks);
    state.document.metadata.id = "00000000-0000-4000-8000-0000000000dd".to_owned();
    let primary = text_path.with_file_name(format!("{}.json", key::progress_keys(&state).primary));

    mode::open(&mut state, None).expect("resume");
    assert_eq!(mode::view(&state).expect("mode").step, 1);
    let mut expected = read_progress(&text_path);
    assert_eq!(expected["marks"], marks, "the text file stays intact");
    assert!(first.signature.starts_with("2:") && crown.signature.starts_with("2:"));
    expected["marks"][first.key.as_str()] = json!(first.signature);
    expected["marks"][tick.as_str()] = json!(crown.signature);
    assert_eq!(read_progress(&primary), expected);

    // Compact JSON makes an unnecessary rewrite by the pretty-printing saver visible.
    let compact = expected.to_string();
    fs::write(&primary, &compact).expect("compact");
    state.cutting = CuttingState::default();
    let reopened = summary(&state).expect("reopen");
    assert_eq!(
        (reopened.done, reopened.changed, reopened.next_step),
        (2, 1, 1)
    );
    assert_eq!(fs::read_to_string(primary).expect("file"), compact);
}

fn stored_pavilion() -> (AppState, PathBuf) {
    let state = unsized_template();
    let id = state.session.design.tier_id_at(0).expect("pavilion id");
    let path = write_progress(&state, &json!({(format!("t{}", id.value())): PAVILION_V1}));
    (state, path)
}

#[test]
fn binding_before_the_solve_defers_upgrade_until_resume() {
    let (mut state, path) = stored_pavilion();
    let original = read_progress(&path);
    sync_progress(&state);
    assert!(state.cutting.progress.has_marks());
    assert_eq!(read_progress(&path), original);

    solve_now(&mut state);
    mode::open(&mut state, None).expect("resume");
    assert_eq!(mode::view(&state).expect("mode").step, 1);
    let cutting = plan(&state).expect("plan");
    let first = &cutting.steps[0];
    assert_eq!(
        read_progress(&path)["marks"][first.key.as_str()],
        first.signature
    );
}

#[test]
fn unreadable_text_never_binds_the_shared_progress_file() {
    let mut state = unsized_template();
    solve_now(&mut state);
    let cutting = plan(&state).expect("plan");
    let first = &cutting.steps[0];
    // The writer refuses this override. The solved cutting values still match the old mark.
    state.session.design.material.refractive_index_override = Some(1.0);
    assert_eq!(key::progress_keys(&state).primary, key::UNREADABLE_KEY);
    let shared = write_progress(&state, &json!({(first.key.as_str()): PAVILION_V1}));
    let original = fs::read(&shared).expect("shared file");

    // A real id still works and does not adopt the shared file.
    let id = "00000000-0000-4000-8000-0000000000ee";
    state.document.metadata.id = id.to_owned();
    sync_progress(&state);
    let progress = &state.cutting.progress;
    assert!(!progress.has_marks());
    progress.set_done(&cutting.steps[1], true);

    state.document.metadata.id.clear();
    sync_progress(&state);
    assert!(!progress.is_bound());
    assert!(!progress.has_marks(), "neither shared nor previous marks");
    progress.set_done(first, true);
    sync_progress(&state);
    assert!(progress.is_done(first), "in memory for this binding");
    progress.reset();
    assert_eq!(fs::read(shared).expect("shared file intact"), original);

    state.document.metadata.id = id.to_owned();
    sync_progress(&state);
    assert!(progress.is_done(&cutting.steps[1]));
    assert!(!progress.is_done(first));
}

#[test]
fn failed_upgrade_keeps_the_old_marks_until_reopen() {
    let (mut state, path) = stored_pavilion();
    solve_now(&mut state);
    let original = read_progress(&path);
    let temp = path.with_extension("json.tmp");
    fs::create_dir(&temp).expect("block the temp file");
    let failed = summary(&state).expect("summary");
    assert_eq!((failed.done, failed.changed, failed.next_step), (0, 1, 0));
    fs::remove_dir(temp).expect("unblock");
    sync_progress(&state);
    assert_eq!(read_progress(&path), original, "no retry on refresh");

    state.cutting = CuttingState::default();
    assert_eq!(summary(&state).expect("reopen").done, 1);
    assert_ne!(read_progress(&path), original);
}
