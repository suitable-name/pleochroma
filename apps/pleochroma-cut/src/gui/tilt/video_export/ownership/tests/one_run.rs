//! What a folder reads back, syncs and writes, for a render job and for a video of one run.

use super::{
    super::records::{HASHED, frame_hash, frame_hash_of},
    *,
};

/// Publishes a frame of its own color at every number of a three-frame video.
fn publish_three(owned: &OwnedFrames<'_>) -> Vec<PathBuf> {
    let paths: Vec<PathBuf> = (0..3)
        .map(|index| frame_path(owned.dir(), index, 3))
        .collect();
    for (shade, path) in (1_u8..).zip(&paths) {
        owned
            .publish_png(path, &square(4, &[shade; 4 * 4 * 4]))
            .unwrap();
    }
    paths
}

/// The names in `folder`, in order.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_picture_is_hashed_from_memory_with_the_same_result() {
    let folder = scratch();
    fs::create_dir_all(&folder).unwrap();
    let mut buffers: Vec<Vec<u8>> = [0_u32, 1, 65_536, 65_537, 131_072]
        .iter()
        .map(|&len| (0..len).map(|at| (at % 251).to_le_bytes()[0]).collect())
        .collect();
    buffers.push(encode_png_with_icc(&[9; 64], 4, 4, ColorSpace::DisplayP3).unwrap());
    for (index, bytes) in buffers.iter().enumerate() {
        let path = folder.join(format!("{index}.bin"));
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            frame_hash_of(bytes),
            frame_hash(&path, bytes.len() as u64).unwrap(),
            "{} bytes",
            bytes.len()
        );
    }

    // A receipt whose hash was made from the file is still accepted.
    let lease = VideoFolder::acquire(&folder.join("job"), "owner").unwrap();
    let (owned, _) = lease.frames("revision", &plan_of(1)).unwrap();
    let target = frame_path(owned.dir(), 0, 1);
    fs::write(&target, &buffers[2]).unwrap();
    let len = buffers[2].len() as u64;
    let hash = frame_hash(&target, len).unwrap();
    let aside = folder.join("aside.bin");
    fs::rename(&target, &aside).unwrap();
    owned.write_receipt(&target, len, hash, None, true).unwrap();
    fs::rename(&aside, &target).unwrap();
    assert!(owned.recover_frame(&target).unwrap() == FrameState::Verified);
    drop(lease);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn no_frame_is_read_back_after_it_was_written() {
    let base = scratch();
    let job = VideoFolder::acquire(&base.join("job"), "owner").unwrap();
    let one_run = VideoFolder::for_one_run(&base.join("clip")).unwrap();
    for (folder, reads) in [(&job, 3), (&one_run, 0)] {
        let (owned, _) = folder.frames("revision", &plan_of(3)).unwrap();
        HASHED.with(|count| count.set(0));
        let paths = publish_three(&owned);
        owned.discard(&paths).unwrap();
        assert_eq!(HASHED.with(std::cell::Cell::get), reads);
    }
    drop((job, one_run));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_video_of_one_run_writes_no_receipt_and_deletes_only_its_own_files() {
    let base = scratch();
    let folder = VideoFolder::for_one_run(&base.join("clip")).unwrap();
    let (owned, existing) = folder.frames("direct", &plan_of(3)).unwrap();
    assert_eq!(existing, [false, false, false]);
    let paths = publish_three(&owned);
    assert_eq!(
        names(folder.root()),
        [
            ".pleochroma-job",
            "frame_1.png",
            "frame_2.png",
            "frame_3.png"
        ]
    );
    assert!(VideoFolder::acquire(folder.root(), "token").is_err());

    let other = b"another picture of another length";
    fs::write(&paths[1], other).unwrap();
    let mut wanted = paths.clone();
    wanted.push(paths[0].clone());
    owned.discard(&wanted).unwrap();

    assert_eq!(names(folder.root()), [".pleochroma-job", "frame_2.png"]);
    assert_eq!(fs::read(&paths[1]).unwrap(), other);
    let next = VideoFolder::for_one_run(&base.join("clip")).unwrap();
    assert_eq!(next.root(), base.join("clip (2)"));
    drop((folder, next));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_video_of_one_run_waits_for_no_disk_sync() {
    let base = scratch();
    let job = VideoFolder::acquire(&base.join("job"), "owner").unwrap();
    let one_run = VideoFolder::for_one_run(&base.join("clip")).unwrap();
    for (folder, synced) in [(&job, true), (&one_run, false)] {
        let (owned, _) = folder.frames("revision", &plan_of(1)).unwrap();
        let path = owned.dir().join("frame_1.png");
        let mut stage = owned.stage(&path).unwrap();
        stage.write_all(b"x").unwrap();
        let published = OwnedFrames::place(stage, &path).unwrap();
        // A drive that cannot sync a folder makes nothing durable.
        let plain = owned.dir().join("plain.bin");
        let mut stage = stage_beside(&plain).unwrap();
        stage.write_all(b"x").unwrap();
        let can_sync = stage.publish_new(&plain).unwrap().is_durable();
        assert_eq!(published.is_durable(), synced && can_sync, "synced {synced}");
    }
    drop((job, one_run));
    fs::remove_dir_all(base).unwrap();
}
