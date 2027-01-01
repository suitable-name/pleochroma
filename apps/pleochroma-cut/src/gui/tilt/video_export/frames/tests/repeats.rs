//! Frames that show an earlier picture again: one file while rendering, every number when the
//! frames stay.

use super::{super::super::ownership::VideoFolder, *};
use pleochroma_net::atomic_write::refuse_hard_links_in;

/// The request of a rock about two axes, 9 frames of which 6 are pictures of their own.
fn two_axes(name: &str) -> (PathBuf, VideoExportRequest) {
    let dir = test_dir(name);
    let mut wanted = request(&dir);
    wanted.axes = vec![0, 2];
    wanted.total_frames = wanted.plan().total();
    assert_eq!(wanted.total_frames, 9);
    (dir, wanted)
}

/// Renders `wanted` into `folder` and returns the paths of the frames.
fn render_into(
    folder: &VideoFolder,
    wanted: &VideoExportRequest,
    recorder: &mut Recorder,
) -> Vec<PathBuf> {
    let (owned, existing) = folder.frames("fixture-revision", &wanted.plan()).unwrap();
    let outcome = render_frames_tapped(
        wanted,
        &owned,
        existing,
        &RenderTaps::default(),
        &AtomicBool::new(false),
        recorder,
    );
    let FramesOutcome::Done(paths) = outcome else {
        panic!("expected every frame on disk");
    };
    paths
}

/// The numbered path of every frame of the video in `dir`.
fn numbered(dir: &Path) -> Vec<PathBuf> {
    (0..9).map(|index| frame_path(dir, index, 9)).collect()
}

/// The names in `dir` that end in `ending`, in order.
fn names(dir: &Path, ending: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(ending))
        .collect();
    found.sort();
    found
}

/// The length and hash the receipt of frame `index` names.
fn proof(dir: &Path, index: usize) -> (serde_json::Value, serde_json::Value) {
    let file = dir.join(format!(".frame_{}.png.record.json", index + 1));
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    (record["len"].clone(), record["hash"].clone())
}

/// Every file of `dir` with its bytes.
fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
    names(dir, "")
        .into_iter()
        .filter(|name| name != ".pleochroma-job")
        .map(|name| {
            let bytes = std::fs::read(dir.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

#[test]
fn a_two_axis_video_writes_each_picture_once() {
    let (dir, wanted) = two_axes("repeats_once");
    let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
    let mut recorder = Recorder::default();
    let paths = render_into(&folder, &wanted, &mut recorder);

    assert_eq!(names(&dir, ".png").len(), 6);
    assert_eq!(names(&dir, ".record.json").len(), 6);
    let expected: Vec<PathBuf> = [0, 1, 0, 3, 0, 5, 6, 7, 6]
        .into_iter()
        .map(|index| frame_path(&dir, index, 9))
        .collect();
    assert_eq!(paths, expected);
    assert_eq!(recorder.saved.len(), 9, "every frame is reported");
    let shares: Vec<f64> = [1, 2, 2, 3, 3, 4, 5, 6, 6]
        .iter()
        .map(|&done: &usize| done as f64 / 6.0)
        .collect();
    assert_eq!(recorder.work, shares);
    assert!(!holds_partials(&dir));
    drop(folder);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole run in a fresh folder, then the numbered sequence.
fn assert_every_number(dir: &Path) {
    assert_eq!(names(dir, ".png").len(), 9);
    let bytes = |index: usize| std::fs::read(frame_path(dir, index, 9)).unwrap();
    for (copy, picture) in [(2, 0), (4, 0), (8, 6)] {
        assert_eq!(bytes(copy), bytes(picture), "frame {copy}");
        assert_eq!(proof(dir, copy), proof(dir, picture), "frame {copy}");
    }
    assert_eq!(names(dir, ".record.json").len(), 9);
}

#[test]
fn a_kept_sequence_has_every_number() {
    let (dir, wanted) = two_axes("repeats_lay_out");
    let plan = wanted.plan();
    let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
    render_into(&folder, &wanted, &mut Recorder::default());
    let (owned, _) = folder.frames("fixture-revision", &plan).unwrap();

    owned.lay_out(&plan).unwrap();
    assert_every_number(&dir);
    let after = contents(&dir);
    owned.lay_out(&plan).unwrap();
    assert_eq!(contents(&dir), after, "the second call changes nothing");

    let (bare, without_links) = two_axes("repeats_lay_out_copied");
    {
        let folder = VideoFolder::acquire(&bare, "fixture").unwrap();
        let links = refuse_hard_links_in(&bare);
        render_into(&folder, &without_links, &mut Recorder::default());
        let (owned, _) = folder.frames("fixture-revision", &plan).unwrap();
        owned.lay_out(&plan).unwrap();
        assert_every_number(&bare);
        assert!(links.refused() > 0);
    }

    let (taken, occupied) = two_axes("repeats_lay_out_foreign");
    {
        let folder = VideoFolder::acquire(&taken, "fixture").unwrap();
        render_into(&folder, &occupied, &mut Recorder::default());
        let (owned, _) = folder.frames("fixture-revision", &plan).unwrap();
        let foreign = frame_path(&taken, 2, 9);
        std::fs::write(&foreign, b"foreign").unwrap();
        owned.lay_out(&plan).unwrap();
        assert_eq!(std::fs::read(&foreign).unwrap(), b"foreign");
        assert!(!taken.join(".frame_3.png.record.json").exists());
        assert_eq!(names(&taken, ".png").len(), 9);
        assert_eq!(names(&taken, ".record.json").len(), 8);
    }

    let gone = frame_path(&dir, 2, 9);
    let receipt = proof(&dir, 2);
    std::fs::remove_file(&gone).unwrap();
    owned.lay_out(&plan).unwrap();
    assert!(gone.is_file());
    assert_eq!(proof(&dir, 2), receipt);

    folder.restart().unwrap();
    drop(folder.frames("two", &plan).unwrap());
    folder.drop_superseded(1, &AtomicBool::new(false)).unwrap();
    assert_eq!(names(&dir, ".png"), [] as [String; 0]);
    assert_eq!(names(&dir, ".record.json"), [] as [String; 0]);
    drop(folder);
    for dir in [dir, bare, taken] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Recovery looks at the pictures, and at the numbered copies of an earlier run.
#[test]
fn a_resumed_video_takes_a_repeat_from_a_frame_already_on_disk() {
    for (name, copy) in [
        ("repeats_resume", None),
        ("repeats_resume_copy", Some(false)),
        ("repeats_resume_changed", Some(true)),
    ] {
        let (dir, wanted) = two_axes(name);
        seed_owned_frame(&dir, 0, 9);
        let first = frame_path(&dir, 0, 9);
        let second = frame_path(&dir, 2, 9);
        match copy {
            Some(false) => {
                std::fs::copy(&first, &second).unwrap();
            }
            Some(true) => std::fs::write(&second, b"changed").unwrap(),
            None => {}
        }
        let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
        let (owned, existing) = folder.frames("fixture-revision", &wanted.plan()).unwrap();
        let on_disk = [true, false, true, false, true, false, false, false, false];
        assert_eq!(existing, on_disk, "{name}");

        if copy == Some(true) {
            let next = dir.join("frames-generation-1");
            assert_eq!(owned.dir(), next, "{name}");
            assert_eq!(std::fs::read(&second).unwrap(), b"changed");
            assert_eq!(names(&next, ".png"), ["frame_1.png"]);
        } else {
            assert_eq!(owned.dir(), dir, "{name}");
        }

        if copy.is_none() {
            let mut recorder = Recorder::default();
            let outcome = render_frames_tapped(
                &wanted,
                &owned,
                existing,
                &RenderTaps::default(),
                &AtomicBool::new(false),
                &mut recorder,
            );
            let FramesOutcome::Done(paths) = outcome else {
                panic!("expected every frame on disk");
            };
            for index in [0, 2, 4] {
                assert_eq!(paths[index], first, "frame {index}");
            }
            assert!(!second.exists(), "a repeat gets no file");
            assert_eq!(recorder.work.first().copied(), Some(0.2));
            assert_eq!(recorder.work.last().copied(), Some(1.0));
            assert_eq!(image::open(&first).unwrap().to_rgba8().as_raw()[0], 7);
        }
        drop(folder);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_job_that_no_longer_keeps_its_frames_removes_the_copies_too() {
    for (name, changed) in [("repeats_discard", false), ("repeats_discard_changed", true)] {
        let (dir, wanted) = two_axes(name);
        let plan = wanted.plan();
        let folder = VideoFolder::acquire(&dir, "fixture").unwrap();
        render_into(&folder, &wanted, &mut Recorder::default());
        let (owned, _) = folder.frames("fixture-revision", &plan).unwrap();
        owned.lay_out(&plan).unwrap();
        let other = frame_path(&dir, 4, 9);
        if changed {
            // A new file, so that the linked picture keeps its bytes.
            std::fs::remove_file(&other).unwrap();
            std::fs::write(&other, b"other bytes").unwrap();
        }

        owned.discard(&numbered(&dir)).unwrap();

        if changed {
            assert_eq!(names(&dir, ".png"), ["frame_5.png"]);
            assert_eq!(std::fs::read(&other).unwrap(), b"other bytes");
        } else {
            assert_eq!(names(&dir, ".png"), [] as [String; 0]);
            assert_eq!(names(&dir, ".record.json"), [] as [String; 0]);
            assert!(dir.join(".pleochroma-job").is_file());
        }
        drop(folder);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
