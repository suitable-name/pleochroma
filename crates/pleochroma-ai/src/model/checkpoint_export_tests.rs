use super::*;
use crate::model::{ModelTier, TrainingMode};
use std::sync::Barrier;

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        loop {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pleochroma-checkpoint-export-test-{}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("test directory: {error}"),
            }
        }
    }

    fn assert_entries(&self, names: &[&str]) {
        let mut entries: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        entries.sort();
        assert_eq!(entries, names);
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn checkpoint(iteration: u64) -> Checkpoint {
    let tier = ModelTier::Small;
    Checkpoint::new(
        TrainingMode::Optimizer,
        tier,
        OBS_LAYOUT_VERSION,
        16,
        iteration,
        23,
        tier.init_network(23),
    )
}

#[test]
fn legacy_tmp_and_reserved_artifacts_are_not_touched() {
    let directory = TestDirectory::new();
    let path = directory.0.join("weights.json");
    let sentinel = directory.0.join("weights.json.tmp");
    let reserved = directory.0.join(".checkpoint-export-sentinel");
    fs::write(&sentinel, b"legacy scratch").unwrap();
    fs::write(&reserved, b"occupied scratch").unwrap();
    let model = checkpoint(1);

    assert!(matches!(
        model.save(&reserved),
        Err(WeightError::Invalid(_))
    ));
    model.save(&path).unwrap();
    assert_eq!(Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap(), model);
    assert_eq!(fs::read(&sentinel).unwrap(), b"legacy scratch");
    assert_eq!(fs::read(&reserved).unwrap(), b"occupied scratch");
    directory.assert_entries(&[
        ".checkpoint-export-sentinel",
        "weights.json",
        "weights.json.tmp",
    ]);
}

#[test]
fn simultaneous_writers_publish_only_complete_checkpoints() {
    let directory = TestDirectory::new();
    let path = directory.0.join("weights.json");
    checkpoint(0).save(&path).unwrap();
    let start = Barrier::new(2);
    let first = checkpoint(1);
    let second = checkpoint(2);
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            start.wait();
            first.save(&path)
        });
        let b = scope.spawn(|| {
            start.wait();
            second.save(&path)
        });
        (a.join().unwrap(), b.join().unwrap())
    });
    let installed = Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap();
    let expected = if installed.iteration == first.iteration {
        assert!(a.is_ok(), "{a:?}");
        assert!(
            b.is_ok() || matches!(b, Err(WeightError::PublicationBusy(_))),
            "{b:?}"
        );
        first
    } else {
        assert!(b.is_ok(), "{b:?}");
        assert!(
            a.is_ok() || matches!(a, Err(WeightError::PublicationBusy(_))),
            "{a:?}"
        );
        second
    };
    assert_eq!(installed, expected);
    directory.assert_entries(&["weights.json"]);
}

struct FaultingFile<'a> {
    file: &'a File,
    fail_while_writing: bool,
}

impl Write for FaultingFile<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.fail_while_writing {
            self.file.write_all(b"{")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        } else {
            self.file.write(data)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "injected flush failure",
        ))
    }
}

#[test]
fn encoding_flush_and_reload_failures_preserve_bytes_and_clean_only_owned_scratch() {
    let directory = TestDirectory::new();
    let path = directory.0.join("weights.json");
    let original = checkpoint(0);
    original.save(&path).unwrap();
    let prior = fs::read(&path).unwrap();
    let candidate = checkpoint(1);

    for fail_while_writing in [true, false] {
        let result = stage_and_publish(
            &candidate,
            &path,
            |file| {
                encode_and_flush(
                    FaultingFile {
                        file,
                        fail_while_writing,
                    },
                    &candidate,
                )?;
                Ok(())
            },
            |_| panic!("faulting writes must stay unpublished"),
        );
        if fail_while_writing {
            assert!(matches!(
                result,
                Err(WeightError::Json(error))
                    if error.io_error_kind() == Some(io::ErrorKind::StorageFull)
            ));
        } else {
            assert!(matches!(
                result,
                Err(WeightError::Io(error)) if error.kind() == io::ErrorKind::BrokenPipe
            ));
        }
        assert_eq!(fs::read(&path).unwrap(), prior);
        directory.assert_entries(&["weights.json"]);
    }
    let interrupted = stage_and_publish(
        &candidate,
        &path,
        |mut file| {
            file.write_all(b"{\"network\":")?;
            Err(io::Error::from(io::ErrorKind::Interrupted).into())
        },
        |_| panic!("incomplete serialization must stay unpublished"),
    );
    assert!(matches!(
        interrupted,
        Err(WeightError::Io(error)) if error.kind() == io::ErrorKind::Interrupted
    ));
    assert_eq!(fs::read(&path).unwrap(), prior);
    directory.assert_entries(&["weights.json"]);

    let different_contents = stage_and_publish(
        &candidate,
        &path,
        |file| {
            encode_and_flush(file, &original)?.sync_all()?;
            Ok(())
        },
        |_| panic!("unequal checkpoints must stay unpublished"),
    );
    assert!(matches!(different_contents, Err(WeightError::Invalid(_))));
    assert_eq!(fs::read(&path).unwrap(), prior);
    directory.assert_entries(&["weights.json"]);
}

#[cfg(unix)]
#[test]
fn post_rename_directory_sync_failure_reports_uncertain_durability() {
    let directory = TestDirectory::new();
    let path = directory.0.join("weights.json");
    checkpoint(0).save(&path).unwrap();
    let candidate = checkpoint(1);
    let mut staged = StagedExport::create(&directory.0).unwrap();
    encode_and_flush(&staged.original, &candidate)
        .unwrap()
        .sync_all()
        .unwrap();
    let result = replace_and_sync(
        &mut staged,
        &path,
        &directory.0,
        || Ok(()),
        |_| Err(io::Error::from(io::ErrorKind::StorageFull)),
    );
    assert!(matches!(
        result,
        Err(WeightError::PublicationUncertain(error)) if error.kind() == io::ErrorKind::StorageFull
    ));
    assert_eq!(
        Checkpoint::load(&path, OBS_LAYOUT_VERSION).unwrap(),
        candidate
    );
    directory.assert_entries(&["weights.json"]);
}

#[test]
fn a_replaced_scratch_path_is_neither_published_nor_cleaned() {
    for guard_accepts in [false, true] {
        let directory = TestDirectory::new();
        let path = directory.0.join("weights.json");
        checkpoint(0).save(&path).unwrap();
        let prior = fs::read(&path).unwrap();
        let displaced = directory.0.join("displaced.json");
        let candidate = checkpoint(1);

        let error = candidate
            .save_guarded(&path, |_| {
                let scratch = fs::read_dir(&directory.0)?
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .find(|entry| {
                        is_reserved_name(&entry.file_name())
                            && entry.path().extension().is_some_and(|ext| ext == "tmp")
                    })
                    .expect("staged artifact exists")
                    .path();
                fs::rename(&scratch, &displaced)?;
                fs::write(scratch, b"another writer's file")?;
                if guard_accepts {
                    Ok(())
                } else {
                    Err(io::Error::from(io::ErrorKind::PermissionDenied))
                }
            })
            .unwrap_err();

        if guard_accepts {
            assert!(
                matches!(error, WeightError::Invalid(message) if message.contains("scratch path changed identity"))
            );
        } else {
            assert!(
                matches!(error, WeightError::Io(error) if error.kind() == io::ErrorKind::PermissionDenied)
            );
        }
        let other_writer = fs::read_dir(&directory.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|entry| entry.extension().is_some_and(|ext| ext == "tmp"))
            .expect("the replacement scratch name survived");
        assert_eq!(fs::read(other_writer).unwrap(), b"another writer's file");
        assert_eq!(fs::read(path).unwrap(), prior);
        assert_eq!(
            Checkpoint::load(&displaced, OBS_LAYOUT_VERSION).unwrap(),
            candidate
        );
    }
}

#[test]
fn destination_guard_and_rename_failures_leave_the_previous_contents() {
    let directory = TestDirectory::new();
    let path = directory.0.join("weights.json");
    let original = checkpoint(0);
    original.save(&path).unwrap();
    let prior = fs::read(&path).unwrap();
    let candidate = checkpoint(1);
    let error = candidate
        .save_guarded(&path, |candidate_file| {
            assert!(candidate_file.metadata()?.len() > 0);
            assert_eq!(fs::read(&path)?, prior);
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "rejected guard",
            ))
        })
        .unwrap_err();
    assert!(
        matches!(error, WeightError::Io(error) if error.kind() == io::ErrorKind::PermissionDenied)
    );
    assert_eq!(fs::read(&path).unwrap(), prior);

    let occupied = directory.0.join("occupied");
    fs::create_dir(&occupied).unwrap();
    fs::write(occupied.join("marker"), b"keep").unwrap();
    assert!(matches!(candidate.save(&occupied), Err(WeightError::Io(_))));
    assert_eq!(fs::read(occupied.join("marker")).unwrap(), b"keep");
    directory.assert_entries(&["occupied", "weights.json"]);
}
