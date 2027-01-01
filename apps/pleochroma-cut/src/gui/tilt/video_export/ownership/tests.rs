use super::{records::frame_hash, *};
use pleochroma_net::atomic_write::refuse_hard_links_in;
use pleochroma_render_jobs::job::new_job_token;
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

mod one_run;
mod waiting;

/// The plan of one axis with `frames` frames.
fn plan_of(frames: u32) -> FramePlan {
    FramePlan::of(&[0], 0.0, f64::from(frames - 1), 1.0)
}

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("video-owned-{}", new_job_token()))
}

/// An sRGB picture of `rgba`, `side` pixels each way.
const fn square(side: u32, rgba: &[u8]) -> FramePicture<'_> {
    FramePicture {
        width: side,
        height: side,
        rgba,
        color_space: ColorSpace::Srgb,
    }
}

#[test]
fn each_frame_carries_the_profile_of_its_color_space() {
    use image::ImageDecoder;
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("revision", &plan_of(4)).unwrap();
    let rgba = [200, 40, 40, 255].repeat(16);
    for (index, space) in [
        ColorSpace::Srgb,
        ColorSpace::DisplayP3,
        ColorSpace::Rec2020,
        ColorSpace::AcesCg,
    ]
    .into_iter()
    .enumerate()
    {
        let target = frame_path(&path, index, 4);
        let picture = FramePicture {
            color_space: space,
            ..square(4, &rgba)
        };
        owned.publish_png(&target, &picture).unwrap();
        let input = std::io::BufReader::new(File::open(&target).unwrap());
        let profile = image::codecs::png::PngDecoder::new(input)
            .unwrap()
            .icc_profile()
            .unwrap();
        let expected = (space != ColorSpace::Srgb)
            .then(|| pleochroma::render_setup::icc_profile::build(space));
        assert_eq!(profile, expected, "{space:?}");
        assert_eq!(
            image::open(&target).unwrap().to_rgba8().as_raw(),
            &rgba,
            "{space:?}"
        );
        if space == ColorSpace::Srgb {
            let plain = encode_png_with_icc(&rgba, 4, 4, space).unwrap();
            assert_eq!(fs::read(&target).unwrap(), plain);
        }
    }
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

/// The writer of the frames, in both kinds of folder: the pixels and the size it was given, no
/// file of a picture that cannot be encoded, and never over a frame.
#[test]
fn a_published_frame_has_the_pixels_and_the_size_it_was_given() {
    let pixels: Vec<u8> = (0..64_u8).map(|index| index.wrapping_mul(7)).collect();
    for one_run in [false, true] {
        let path = scratch();
        let lease = if one_run {
            VideoFolder::for_one_run(&path.join("clip")).unwrap()
        } else {
            VideoFolder::acquire(&path, "owner").unwrap()
        };
        let (owned, _) = lease.frames("revision", &plan_of(2)).unwrap();
        let first = frame_path(owned.dir(), 0, 2);
        let second = frame_path(owned.dir(), 1, 2);

        owned.publish_png(&first, &square(4, &pixels)).unwrap();
        let read = image::open(&first).unwrap().to_rgba8();
        assert_eq!(read.dimensions(), (4, 4), "{one_run}");
        assert_eq!(read.as_raw(), &pixels, "{one_run}");
        let written = fs::read(&first).unwrap();

        owned.publish_png(&second, &square(4, &[0; 3])).unwrap_err();
        assert!(!second.exists(), "{one_run}");
        assert!(!record_path(&second).unwrap().exists(), "{one_run}");

        let taken = owned.publish_png(&first, &square(4, &pixels)).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists, "{one_run}");
        assert_eq!(fs::read(&first).unwrap(), written, "{one_run}");
        assert_no_stages(owned.dir());

        drop(lease);
        fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn copied_receipts_and_damaged_frames_cannot_join_a_resumed_picture() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (old, _) = lease.frames("light-a", &plan_of(3)).unwrap();
    let first = frame_path(&path, 0, 3);
    let damaged = frame_path(&path, 1, 3);
    let moved = frame_path(&path, 2, 3);
    old.publish_png(&first, &square(4, &[4; 4 * 4 * 4])).unwrap();
    old.publish_png(&damaged, &square(4, &[7; 4 * 4 * 4])).unwrap();
    fs::copy(&first, &moved).unwrap();
    fs::copy(record_path(&first).unwrap(), record_path(&moved).unwrap()).unwrap();
    fs::write(&damaged, b"damaged").unwrap();

    let (recovered, existing) = lease.frames("light-a", &plan_of(3)).unwrap();
    assert_ne!(recovered.dir(), &path);
    assert_eq!(existing, [true, false, false]);
    assert_eq!(
        fs::read(frame_path(recovered.dir(), 0, 3)).unwrap(),
        fs::read(&first).unwrap(),
    );
    assert_eq!(fs::read(&moved).unwrap(), fs::read(&first).unwrap());
    assert_eq!(fs::read(&damaged).unwrap(), b"damaged");
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_tilt_video_is_written_where_hard_links_are_refused() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let links = refuse_hard_links_in(&path);
    let (owned, _) = lease.frames("revision", &plan_of(2)).unwrap();
    let first = frame_path(owned.dir(), 0, 2);
    let second = frame_path(owned.dir(), 1, 2);
    owned.publish_png(&first, &square(4, &[9; 64])).unwrap();
    let receipt = owned.receipt(&first).unwrap().expect("a receipt");
    owned
        .write_receipt(&second, receipt.len, receipt.hash, None, true)
        .unwrap();
    link_or_copy_new(&first, &second).unwrap();
    let duplicate = owned
        .publish_png(&first, &square(4, &[4; 64]))
        .unwrap_err();
    assert_eq!(duplicate.kind(), io::ErrorKind::AlreadyExists);
    let original = fs::read(&first).unwrap();
    assert_eq!(fs::read(&second).unwrap(), original);
    assert_eq!(image::open(&first).unwrap().to_rgba8().as_raw()[0], 9);
    assert_no_stages(owned.dir());
    drop(lease);

    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (verified, usable) = lease.frames("revision", &plan_of(2)).unwrap();
    assert_eq!(usable, [true, true]);
    assert_eq!(verified.verified_count(&plan_of(2)), 2);
    assert_no_stages(verified.dir());
    assert!(links.refused() > 0);

    fs::write(&second, b"damaged").unwrap();
    let (recovered, usable) = lease.frames("revision", &plan_of(2)).unwrap();
    assert_ne!(recovered.dir(), &path);
    assert_eq!(usable, [true, false]);
    assert_eq!(fs::read(frame_path(recovered.dir(), 0, 2)).unwrap(), original);
    assert_eq!(fs::read(&second).unwrap(), b"damaged");
    assert_no_stages(recovered.dir());
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

fn assert_no_stages(folder: &Path) {
    for entry in fs::read_dir(folder).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(!is_stage_name(&name.to_string_lossy()), "{name:?}");
    }
}

#[test]
fn an_interrupted_frame_publication_recovers_the_completed_stage() {
    use image::ImageEncoder;
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded)
        .write_image(&[3; 64], 4, 4, image::ExtendedColorType::Rgba8)
        .unwrap();
    for refused in [false, true] {
        let path = scratch();
        let lease = VideoFolder::acquire(&path, "owner").unwrap();
        let (owned, _) = lease.frames("revision", &plan_of(2)).unwrap();
        let target = frame_path(owned.dir(), 0, 2);
        let staging = ".pleochroma-stage-1-2-3.part";
        let staged = owned.dir().join(staging);
        fs::write(&staged, &encoded).unwrap();
        let len = fs::metadata(&staged).unwrap().len();
        let hash = frame_hash(&staged, len).unwrap();
        owned
            .write_receipt(&target, len, hash, Some(staging), true)
            .unwrap();
        assert!(!target.exists());
        drop(lease);
        let links = refused.then(|| refuse_hard_links_in(&path));

        let next = VideoFolder::acquire(&path, "owner").unwrap();
        let (_, found) = next.frames("revision", &plan_of(2)).unwrap();
        assert_eq!(found, [true, false]);
        assert_eq!(fs::read(&target).unwrap(), encoded);
        assert!(!staged.exists());
        if let Some(links) = links {
            assert_eq!(links.refused(), 1);
        }
        drop(next);
        fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn a_continued_job_removes_the_staged_files_of_a_crash() {
    const STAGE: &str = ".pleochroma-stage-1-2-3.part";
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    lease.restart().unwrap();
    let one = path.join("frames-generation-1");
    let seven = path.join("frames-generation-7");
    fs::create_dir(&seven).unwrap();
    let folder_named_so = path.join(".pleochroma-stage-9-9-9.part");
    fs::create_dir(&folder_named_so).unwrap();
    fs::write(path.join(STAGE), b"root stage").unwrap();
    fs::write(one.join(STAGE), b"generation stage").unwrap();
    fs::write(path.join("foreign.partial"), b"foreign").unwrap();
    fs::write(seven.join(STAGE), b"not ours").unwrap();
    drop(lease);

    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("r", &plan_of(3)).unwrap();
    assert_eq!(owned.dir(), one);
    assert!(!path.join(STAGE).exists());
    assert!(!one.join(STAGE).exists());
    assert_eq!(fs::read(path.join("foreign.partial")).unwrap(), b"foreign");
    assert!(folder_named_so.is_dir());
    assert_eq!(fs::read(seven.join(STAGE)).unwrap(), b"not ours");
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn only_a_current_completed_stage_can_supply_a_missing_frame() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("revision", &plan_of(2)).unwrap();
    let target = frame_path(owned.dir(), 0, 2);
    let reference = path.join("expected");
    fs::write(&reference, b"frame").unwrap();
    let hash = frame_hash(&reference, 5).unwrap();
    for (name, bytes) in [
        (Some(".video-0123456789abcdef0123456789abcdef.partial"), b"frame"),
        (Some(".pleochroma-stage-1-2-3.part"), b"wrong"),
        (None, b"frame"),
    ] {
        if let Some(name) = name {
            fs::write(owned.dir().join(name), bytes).unwrap();
        }
        owned
            .write_receipt(&target, 5, hash.clone(), name, true)
            .unwrap();
        assert!(matches!(owned.recover_frame(&target).unwrap(), FrameState::Missing));
        assert!(!target.exists());
        assert!(!record_path(&target).unwrap().exists());
    }
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn an_empty_reserved_frame_is_foreign_and_needs_a_new_generation() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("revision", &plan_of(2)).unwrap();
    let first = frame_path(owned.dir(), 0, 2);
    let staging = ".pleochroma-stage-1-2-3.part";
    let staged = owned.dir().join(staging);
    fs::write(&staged, b"frame").unwrap();
    let hash = frame_hash(&staged, 5).unwrap();
    owned
        .write_receipt(&first, 5, hash.clone(), Some(staging), true)
        .unwrap();
    fs::write(&first, b"").unwrap();
    assert!(matches!(owned.recover_frame(&first).unwrap(), FrameState::Foreign));

    let second = frame_path(owned.dir(), 1, 2);
    fs::write(&second, b"occupied").unwrap();
    let error = owned
        .write_receipt(&second, 5, hash, Some(staging), true)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(!record_path(&second).unwrap().exists());

    let (recovered, found) = lease.frames("revision", &plan_of(2)).unwrap();
    assert_ne!(recovered.dir(), owned.dir());
    assert_eq!(found, [false, false]);
    assert_eq!(fs::read(&first).unwrap(), [] as [u8; 0]);
    assert_eq!(fs::read(&second).unwrap(), b"occupied");
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_discarded_frame_can_be_rerendered_with_different_bytes() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("revision", &plan_of(1)).unwrap();
    let target = frame_path(&path, 0, 1);
    owned
        .publish_png(&target, &square(4, &[10; 4 * 4 * 4]))
        .unwrap();
    owned.discard(std::slice::from_ref(&target)).unwrap();
    assert!(!target.exists());
    let (rerender, found) = lease.frames("revision", &plan_of(1)).unwrap();
    assert_eq!(found, [false]);
    rerender
        .publish_png(&target, &square(4, &[11; 4 * 4 * 4]))
        .unwrap();
    assert_eq!(rerender.verified_count(&plan_of(1)), 1);
    assert_eq!(image::open(&target).unwrap().to_rgba8().as_raw()[0], 11);
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

/// The names of the generation folders in `folder`, in order.
fn generations(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(GENERATION_PREFIX))
        .collect();
    names.sort();
    names
}

fn revision_of(folder: &Path) -> String {
    serde_json::from_slice(&fs::read(folder.join(REVISION_FILE)).unwrap()).unwrap()
}

#[test]
fn a_second_restart_opens_no_second_generation() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    lease.restart().unwrap();
    lease.restart().unwrap();
    assert_eq!(generations(&path), ["frames-generation-1"]);

    let one = path.join("frames-generation-1");
    for _ in 0..2 {
        let (owned, found) = lease.frames("one", &plan_of(3)).unwrap();
        assert_eq!(owned.dir(), one);
        assert_eq!(found, [false; 3]);
    }
    assert_eq!(revision_of(&one), "one");

    lease.restart().unwrap();
    let two = path.join("frames-generation-2");
    assert_eq!(lease.frames("two", &plan_of(3)).unwrap().0.dir(), two);
    assert_eq!(revision_of(&two), "two");

    fs::write(two.join(REVISION_FILE), b"{").unwrap();
    lease.restart().unwrap();
    let three = path.join("frames-generation-3");
    assert_eq!(lease.frames("three", &plan_of(3)).unwrap().0.dir(), three);
    assert_eq!(revision_of(&three), "three");
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

/// Everything below `folder` but the locked owner marker: the bytes of a file, the target of a
/// link.
fn tree(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_str() == Some(FRAME_MARKER_FILE) {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        let bytes = if kind.is_dir() {
            found.extend(tree(&path));
            Vec::new()
        } else if kind.is_symlink() {
            fs::read_link(&path)
                .unwrap()
                .into_os_string()
                .into_encoded_bytes()
        } else {
            fs::read(&path).unwrap()
        };
        found.insert(path, bytes);
    }
    found
}

/// A video folder whose generation 0 holds every kind of file a clean-up can meet, with
/// generation 1 behind it.
struct Older {
    path: PathBuf,
    lease: VideoFolder,
    /// The bytes of frame 1 and of its receipt, for copies made after they are gone.
    frame_one: Vec<u8>,
    receipt_one: Vec<u8>,
}

impl Older {
    fn frame(&self, number: usize) -> PathBuf {
        frame_path(&self.path, number - 1, 8)
    }

    /// A folder `name` with a manifest that says `number`, a copy of frame 1 and a copy of its
    /// receipt that says `generation`, the number in the folder's name: only the folder's own
    /// checks keep that frame.
    fn copied_folder(&self, name: &str, number: u64, generation: u64) -> PathBuf {
        let folder = self.path.join(name);
        fs::create_dir(&folder).unwrap();
        self.lease
            .write_generation(&folder.join(GENERATION_FILE), number)
            .unwrap();
        let frame = frame_path(&folder, 0, 8);
        fs::write(&frame, &self.frame_one).unwrap();
        let mut record: FrameRecord = serde_json::from_slice(&self.receipt_one).unwrap();
        record.generation = generation;
        write_json(&record_path(&frame).unwrap(), &record).unwrap();
        folder
    }
}

fn older_generation() -> Older {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("one", &plan_of(8)).unwrap();
    let at = |number: usize| frame_path(&path, number - 1, 8);
    for (number, shade) in [(1, 10_u8), (2, 20), (3, 30), (4, 40), (7, 70)] {
        owned
            .publish_png(&at(number), &square(2, &[shade; 16]))
            .unwrap();
    }
    let frame_one = fs::read(at(1)).unwrap();
    let receipt_one = fs::read(record_path(&at(1)).unwrap()).unwrap();

    fs::copy(at(1), at(5)).unwrap();
    fs::copy(at(1), at(6)).unwrap();
    fs::write(record_path(&at(6)).unwrap(), &receipt_one).unwrap();
    fs::copy(at(1), path.join("frame_best.png")).unwrap();
    fs::hard_link(at(2), path.join("linked.png")).unwrap();
    edit_in_place(&at(3));
    fs::rename(at(4), path.join("kept.png")).unwrap();
    #[cfg(unix)]
    {
        let moved = path.join("moved.png");
        fs::rename(at(7), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, at(7)).unwrap();
    }
    #[cfg(not(unix))]
    edit_in_place(&at(7));
    fs::write(path.join("notes.txt"), b"notes").unwrap();
    fs::write(at(8), b"a foreign picture").unwrap();
    fs::write(record_path(&at(8)).unwrap(), b"{").unwrap();

    lease.restart().unwrap();
    let (second, _) = lease.frames("two", &plan_of(8)).unwrap();
    second
        .publish_png(&frame_path(second.dir(), 0, 8), &square(2, &[90; 16]))
        .unwrap();
    let older = Older {
        path,
        lease,
        frame_one,
        receipt_one,
    };
    older.copied_folder("frames-generation-01", 1, 1);
    older
}

/// Other bytes of the same length.
fn edit_in_place(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    for byte in &mut bytes {
        *byte = !*byte;
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn only_proven_frames_of_older_generations_go() {
    let older = older_generation();
    let (path, lease) = (&older.path, &older.lease);
    let never = AtomicBool::new(false);
    let everything = tree(path);

    lease.drop_superseded(1, &AtomicBool::new(true)).unwrap();
    assert_eq!(tree(path), everything, "a raised stop");
    lease.drop_superseded(0, &never).unwrap();
    assert_eq!(tree(path), everything, "nothing is older than 0");

    let (one, two, four) = (older.frame(1), older.frame(2), older.frame(4));
    let second_bytes = fs::read(&two).unwrap();
    let fourth_bytes = fs::read(path.join("kept.png")).unwrap();
    let error = lease
        .drop_superseded_with(1, &never, &|seen: &Published| {
            if seen.path() == one {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                seen.withdraw()
            }
        })
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(one.is_file() && record_path(&one).unwrap().is_file());
    assert!(!two.exists() && !record_path(&two).unwrap().exists());
    assert!(!record_path(&four).unwrap().exists());
    assert_eq!(fs::read(path.join("linked.png")).unwrap(), second_bytes);
    assert_eq!(fs::read(path.join("kept.png")).unwrap(), fourth_bytes);

    let mut expected = tree(path);
    expected.remove(&one);
    expected.remove(&record_path(&one).unwrap());
    lease.drop_superseded(1, &never).unwrap();
    assert_eq!(tree(path), expected, "only the proven frame goes");
    lease.drop_superseded(1, &never).unwrap();
    assert_eq!(tree(path), expected, "the second time changes nothing");

    lease.restart().unwrap();
    lease.frames("three", &plan_of(8)).unwrap();
    let odd_name = path.join("frames-generation-01");
    let odd_before = tree(&odd_name);
    lease.drop_superseded(2, &never).unwrap();
    assert!(!path.join("frames-generation-1").exists());
    assert_eq!(tree(&odd_name), odd_before, "a leading zero is no generation");

    folders_that_are_not_ours_stay(&older);
    let path = older.path.clone();
    drop(older);
    fs::remove_dir_all(path).unwrap();
}

/// A folder of another owner, one with a damaged manifest, one whose manifest names another
/// number, and a link.
fn folders_that_are_not_ours_stay(older: &Older) {
    let seven = older.copied_folder("frames-generation-7", 7, 7);
    fs::remove_file(seven.join(GENERATION_FILE)).unwrap();
    let another = Generation {
        owner: Owner {
            version: VERSION,
            token: "another".to_owned(),
        },
        number: 7,
    };
    write_json(&seven.join(GENERATION_FILE), &another).unwrap();
    let eight = older.copied_folder("frames-generation-8", 8, 8);
    fs::write(eight.join(GENERATION_FILE), b"{").unwrap();
    let six = older.copied_folder("frames-generation-6", 1, 6);
    let outside = scratch();
    fs::create_dir(&outside).unwrap();
    #[cfg(unix)]
    {
        let owned = OwnedFrames {
            dir: outside.clone(),
            number: 5,
            revision: "five".to_owned(),
            folder: &older.lease,
        };
        owned
            .publish_png(&frame_path(&outside, 0, 8), &square(2, &[50; 16]))
            .unwrap();
        older
            .lease
            .write_generation(&outside.join(GENERATION_FILE), 5)
            .unwrap();
        std::os::unix::fs::symlink(&outside, older.path.join("frames-generation-5")).unwrap();
    }
    let folders = [seven, eight, six, outside.clone()];
    let before: Vec<_> = folders.iter().map(|folder| tree(folder)).collect();

    older
        .lease
        .drop_superseded(9, &AtomicBool::new(false))
        .unwrap();

    let after: Vec<_> = folders.iter().map(|folder| tree(folder)).collect();
    assert_eq!(after, before);
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn a_file_put_there_while_the_hash_is_read_stays() {
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    let (owned, _) = lease.frames("one", &plan_of(8)).unwrap();
    let target = frame_path(&path, 0, 8);
    owned
        .publish_png(&target, &square(2, &[10; 16]))
        .unwrap();
    lease.restart().unwrap();
    lease.frames("two", &plan_of(8)).unwrap();

    lease
        .drop_superseded_with(1, &AtomicBool::new(false), &|seen: &Published| {
            fs::write(seen.path(), b"a picture of mine")?;
            seen.withdraw()
        })
        .unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"a picture of mine");
    assert!(record_path(&target).unwrap().is_file());
    drop(lease);
    fs::remove_dir_all(path).unwrap();
}

/// What a run or somebody else leaves in a claimed folder.
type Fill = fn(&Path, &VideoFolder);

fn nothing(_: &Path, _: &VideoFolder) {}

fn prepared(_: &Path, lease: &VideoFolder) {
    lease.frames("a", &plan_of(3)).unwrap();
}

fn restarted(path: &Path, lease: &VideoFolder) {
    prepared(path, lease);
    lease.restart().unwrap();
    lease.restart().unwrap();
}

fn one_frame(path: &Path, lease: &VideoFolder) {
    let (owned, _) = lease.frames("a", &plan_of(3)).unwrap();
    let target = frame_path(path, 0, 3);
    owned.publish_png(&target, &square(2, &[8; 16])).unwrap();
}

fn notes(path: &Path, _: &VideoFolder) {
    fs::write(path.join("notes.txt"), b"notes").unwrap();
}

fn clip(path: &Path, _: &VideoFolder) {
    fs::write(path.join("clip.mp4"), b"video").unwrap();
}

fn folder_without_a_record(path: &Path, _: &VideoFolder) {
    fs::create_dir(path.join("frames-generation-7")).unwrap();
}

fn foreign_in_a_generation(path: &Path, lease: &VideoFolder) {
    prepared(path, lease);
    lease.restart().unwrap();
    fs::write(path.join("frames-generation-1").join("mine.png"), b"mine").unwrap();
}

#[cfg(unix)]
fn a_link_for_a_record(path: &Path, _: &VideoFolder) {
    std::os::unix::fs::symlink("elsewhere", path.join(GENERATION_FILE)).unwrap();
}

fn optical(path: &Path, _: &VideoFolder) {
    fs::write(path.join("optical.txt"), b"optical").unwrap();
}

#[test]
fn an_unused_video_folder_goes_and_a_used_one_stays() {
    let cases: &[(&str, Fill, bool)] = &[
        ("claimed only", nothing, true),
        ("prepared", prepared, true),
        ("restarted", restarted, true),
        ("a frame", one_frame, false),
        ("notes.txt", notes, false),
        ("clip.mp4", clip, false),
        ("a folder without a record", folder_without_a_record, false),
        ("a foreign file in a generation", foreign_in_a_generation, false),
        #[cfg(unix)]
        ("a link", a_link_for_a_record, false),
        ("optical.txt", optical, false),
    ];
    for &(name, fill, unused) in cases {
        let path = scratch();
        let lease = VideoFolder::acquire(&path, "owner").unwrap();
        fill(&path, &lease);
        let before = tree(&path);
        assert_eq!(lease.release_unused().unwrap(), unused, "{name}");
        if unused {
            assert!(!path.exists(), "{name}");
            continue;
        }
        assert_eq!(tree(&path), before, "{name}");
        let marker = fs::read(path.join(FRAME_MARKER_FILE)).unwrap();
        let owner: Owner = serde_json::from_slice(&marker).unwrap();
        assert_eq!(owner.token, "owner", "{name}");
        fs::remove_dir_all(path).unwrap();
    }

    // The last step alone: it takes an empty folder, and leaves one a file came into.
    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    assert!(lease.remove_marker_and_folder().unwrap());
    assert!(!path.exists());
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    fs::write(path.join("late.png"), b"late").unwrap();
    assert!(!lease.remove_marker_and_folder().unwrap());
    assert_eq!(fs::read(path.join("late.png")).unwrap(), b"late");
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_folder_is_given_back_only_to_its_own_job() {
    let path = scratch();
    drop(VideoFolder::acquire(&path, "owner").unwrap());
    assert!(!VideoFolder::release_unused_at(&path, "other").unwrap());
    assert!(path.join(FRAME_MARKER_FILE).is_file());

    let missing = scratch();
    assert!(!VideoFolder::release_unused_at(&missing, "owner").unwrap());
    assert!(!missing.exists());

    let bare = scratch();
    fs::create_dir(&bare).unwrap();
    assert!(!VideoFolder::release_unused_at(&bare, "owner").unwrap());
    assert_eq!(fs::read_dir(&bare).unwrap().count(), 0);

    let odd = scratch();
    fs::create_dir_all(odd.join(FRAME_MARKER_FILE)).unwrap();
    assert!(!VideoFolder::release_unused_at(&odd, "owner").unwrap());
    assert!(odd.join(FRAME_MARKER_FILE).is_dir());

    let held = VideoFolder::acquire(&path, "owner").unwrap();
    let error = VideoFolder::release_unused_at(&path, "owner").unwrap_err();
    assert!(error.to_string().contains("is in use"), "{error}");
    assert!(path.join(FRAME_MARKER_FILE).is_file());
    drop(held);

    assert!(VideoFolder::release_unused_at(&path, "owner").unwrap());
    assert!(!path.exists());
    fs::remove_dir_all(bare).unwrap();
    fs::remove_dir_all(odd).unwrap();
}

#[test]
fn release_removes_the_bookkeeping_and_keeps_the_legend_on_request() {
    for keep_legend in [true, false] {
        let path = scratch();
        let lease = VideoFolder::acquire(&path, "owner").unwrap();
        drop(lease.frames("r", &plan_of(1)).unwrap());
        fs::write(path.join("optical.txt"), b"optical").unwrap();
        lease.release(keep_legend).unwrap();
        if keep_legend {
            let left: Vec<_> = fs::read_dir(&path)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(left, [std::ffi::OsString::from("optical.txt")]);
            fs::remove_dir_all(path).unwrap();
        } else {
            assert!(!path.exists());
        }
    }

    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    lease.release(false).unwrap();
    assert!(!path.exists());

    let path = scratch();
    let lease = VideoFolder::acquire(&path, "owner").unwrap();
    fs::create_dir(path.join(REVISION_FILE)).unwrap();
    assert!(lease.release(false).is_err());
    assert!(path.join(FRAME_MARKER_FILE).is_file());
    fs::remove_dir_all(path).unwrap();
}
