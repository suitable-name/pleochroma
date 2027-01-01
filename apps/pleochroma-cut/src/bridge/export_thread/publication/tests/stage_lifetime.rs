//! When a stage exists in the export folder: only while finished bytes are written to it, and
//! not for long after an export was killed.

use super::super::{publish, publish_with};
use pleochroma_net::atomic_write::{StagedFile, is_stage_name};
use std::{
    ffi::OsString,
    fs::{self, File},
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime},
};

#[test]
fn the_picture_is_encoded_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let picture = vec![7_u8; 100_000];
    let place = |stage: StagedFile, target: &Path| {
        let entries: Vec<OsString> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let name = stage.path().file_name().unwrap().to_owned();
        assert_eq!(entries, std::slice::from_ref(&name));
        assert_eq!(fs::metadata(stage.path()).unwrap().len(), 100_000);
        assert!(is_stage_name(name.to_str().unwrap()), "{name:?}");
        stage.publish_new(target)
    };

    let result = publish_with(&wanted, &picture, None, &AtomicBool::new(false), &place);

    assert_eq!(result.unwrap(), Some(wanted.clone()));
    assert!(wanted.is_file());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn an_export_sweeps_the_stage_a_killed_export_left() {
    let dir = tempfile::tempdir().unwrap();
    let left = |name: &str, hours: u64| {
        let path = dir.path().join(name);
        fs::write(&path, b"half").unwrap();
        let modified = SystemTime::now()
            .checked_sub(Duration::from_secs(hours * 3600))
            .unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        path
    };
    let old = left(".pleochroma-stage-1-1-1.part", 25);
    let young = left(".pleochroma-stage-1-1-2.part", 23);
    let wanted = dir.path().join("stone.png");

    let result = publish(&wanted, b"PNG", None, &AtomicBool::new(false));

    assert_eq!(result.unwrap(), Some(wanted));
    assert!(!old.exists());
    assert_eq!(fs::read(young).unwrap(), b"half");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
