use super::*;

mod stage_lifetime;

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_net::atomic_write::refuse_hard_links_in;
use std::{cell::{Cell, RefCell}, sync::Barrier};

fn assert_pair(path: &Path, image: &[u8], legend: &[u8]) {
    assert_eq!(fs::read(path).unwrap(), image);
    assert_eq!(
        fs::read(path.with_extension("optical.txt")).unwrap(),
        legend
    );
}

#[test]
fn a_still_and_its_legend_are_published_where_hard_links_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let links = refuse_hard_links_in(dir.path());
    let cancel = AtomicBool::new(false);
    for (name, legend) in [("stone.png", Some("optics")), ("stone (2).png", Some("optics")), ("stone (3).png", None)] {
        let path = publish(&wanted, b"PNG", legend, &cancel).unwrap().unwrap();
        assert_eq!(path, dir.path().join(name));
        if legend.is_some() {
            assert_pair(&path, b"PNG", b"optics");
        } else {
            assert_eq!(fs::read(&path).unwrap(), b"PNG");
            assert!(!path.with_extension("optical.txt").exists());
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
    assert_eq!(links.refused(), 5);
}

#[test]
fn a_picture_never_exists_without_its_legend() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let placed = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
            if target == wanted {
                assert_eq!(fs::read(wanted.with_extension("optical.txt")).unwrap(), b"optics");
            } else {
                assert!(!wanted.exists());
            }
            stage.publish_new(target)
        }
    ).unwrap();
    assert_eq!(placed.as_deref(), Some(wanted.as_path()));
    assert_pair(&wanted, b"PNG", b"optics");
}

#[test]
fn racing_exporters_return_distinct_complete_pairs() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let ready = Barrier::new(2);
    let paths = std::thread::scope(|scope| {
        let start = |image: &'static [u8], legend: &'static str| {
            let ready = &ready;
            let wanted = &wanted;
            scope.spawn(move || {
                let first = Cell::new(true);
                publish_with(
                    wanted, image, Some(legend), &AtomicBool::new(false), &|stage, target| {
                        if first.replace(false) {
                            ready.wait();
                        }
                        stage.publish_new(target)
                    },
                ).unwrap().unwrap()
            })
        };
        let first = start(b"first PNG", "first optics");
        let second = start(b"second PNG", "second optics");
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert!(paths.contains(&wanted));
    assert!(paths.contains(&dir.path().join("stone (2).png")));
    assert_pair(&paths[0], b"first PNG", b"first optics");
    assert_pair(&paths[1], b"second PNG", b"second optics");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
    let jobs = Page::topic("23-render-jobs");
    assert!(jobs.contains("`stone (2).png` and `stone (2).optical.txt`"));
    assert!(jobs.contains("A picture is never written over an existing file"));
}

#[test]
fn a_late_picture_keeps_its_bytes_and_the_export_reuses_the_finished_stage() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.PNG");
    let stages = RefCell::new(Vec::new());
    let output = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
            if target.extension().is_some_and(|ext| ext == "PNG") {
                stages.borrow_mut().push(stage.path().to_path_buf());
            }
            if target == wanted {
                fs::write(target, b"late").unwrap();
            }
            stage.publish_new(target)
        },
    ).unwrap().unwrap();
    assert_eq!(output, dir.path().join("stone (2).PNG"));
    assert_eq!(fs::read(&wanted).unwrap(), b"late");
    assert!(!wanted.with_extension("optical.txt").exists());
    assert_pair(&output, b"PNG", b"optics");
    let stages = stages.into_inner();
    assert_eq!(stages.len(), 2);
    assert_eq!(stages[0], stages[1]);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_late_legend_is_left_alone_and_the_export_uses_the_next_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let first_legend = wanted.with_extension("optical.txt");
    let output = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
            if target == first_legend {
                fs::write(target, b"late optics").unwrap();
            }
            stage.publish_new(target)
        },
    ).unwrap().unwrap();
    assert_eq!(output, dir.path().join("stone (2).png"));
    assert!(!wanted.exists());
    assert_eq!(fs::read(first_legend).unwrap(), b"late optics");
    assert_pair(&output, b"PNG", b"optics");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_failed_legend_or_picture_leaves_no_partial_export() {
    for fail_picture in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let wanted = dir.path().join("stone.png");
        let reason = if fail_picture { "no picture" } else { "no legend" };
        let refusal = publish_with(
            &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
                if (target == wanted) == fail_picture {
                    return Err(PublishError::for_test(io::Error::other(reason), stage));
                }
                stage.publish_new(target)
            },
        ).unwrap_err();
        assert_eq!(refusal.to_string(), reason);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn failed_picture_withdraws_only_the_legend_it_published() {
    for foreign_folder in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let wanted = dir.path().join("stone.png");
        let legend = wanted.with_extension("optical.txt");
        let refused = publish_with(
            &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
                if target != wanted {
                    return stage.publish_new(target);
                }
                if foreign_folder {
                    fs::remove_file(&legend).unwrap();
                    fs::create_dir(&legend).unwrap();
                    fs::write(legend.join("kept.txt"), b"foreign").unwrap();
                } else {
                    let replacement = dir.path().join("other.txt");
                    fs::write(&replacement, b"foreign").unwrap();
                    fs::rename(replacement, &legend).unwrap();
                }
                Err(PublishError::for_test(io::Error::other("no picture"), stage))
            },
        ).unwrap_err();
        assert_eq!(refused.to_string(), "no picture");
        let foreign = if foreign_folder { legend.join("kept.txt") } else { legend };
        assert_eq!(fs::read(foreign).unwrap(), b"foreign");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn a_picture_without_a_legend_retries_if_a_legend_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let legend = wanted.with_extension("optical.txt");
    let output = publish_with(
        &wanted, b"PNG", None, &AtomicBool::new(false), &|stage, target| {
            let published = stage.publish_new(target)?;
            if target == wanted {
                fs::write(&legend, b"foreign optics").unwrap();
            }
            Ok(published)
        },
    ).unwrap().unwrap();
    assert_eq!(output, dir.path().join("stone (2).png"));
    assert!(!wanted.exists());
    assert_eq!(fs::read(legend).unwrap(), b"foreign optics");
    assert_eq!(fs::read(&output).unwrap(), b"PNG");
    assert!(!output.with_extension("optical.txt").exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn cancellation_after_publication_starts_withdraws_both_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let cancel = AtomicBool::new(false);
    let output = publish_with(
        &wanted, b"PNG", Some("optics"), &cancel, &|stage, target| {
            let published = stage.publish_new(target)?;
            if target == wanted {
                cancel.store(true, Ordering::Release);
            }
            Ok(published)
        },
    ).unwrap();
    assert_eq!(output, None);
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn cancellation_before_publication_places_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let output = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(true), &|_, _| {
            panic!("cancelled export cannot place a file");
        },
    ).unwrap();
    assert_eq!(output, None);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn an_existing_picture_or_legend_reserves_the_stem() {
    for ext in ["png", "optical.txt"] {
        let dir = tempfile::tempdir().unwrap();
        let wanted = dir.path().join("stone.png");
        let occupied = wanted.with_extension(ext);
        fs::write(&occupied, b"existing output").unwrap();
        let chosen = publish(&wanted, b"PNG", Some("optics"), &AtomicBool::new(false)).unwrap().unwrap();
        assert_eq!(chosen, dir.path().join("stone (2).png"));
        assert_pair(&chosen, b"PNG", b"optics");
        assert_eq!(fs::read(occupied).unwrap(), b"existing output");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }
}

#[test]
fn a_leftover_claim_does_not_block_the_export_name() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let key = pleochroma_net::messages::hash_hex(&pleochroma_net::messages::content_hash(b"stone.optical.txt"));
    let claim = dir.path().join(format!(".pleochroma-still-claim-{key}"));
    fs::write(&claim, b"foreign").unwrap();
    assert_eq!(
        publish(&wanted, b"PNG", Some("optics"), &AtomicBool::new(false)).unwrap().as_deref(),
        Some(wanted.as_path())
    );
    assert_pair(&wanted, b"PNG", b"optics");
    assert_eq!(fs::read(claim).unwrap(), b"foreign");
}

#[test]
fn collisions_work_without_an_extension_and_require_a_filename_stem() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone");
    fs::write(&wanted, b"existing").unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(publish(&wanted, b"PNG", None, &cancel).unwrap(), Some(dir.path().join("stone (2)")));
    let invalid = dir.path().join("..");
    let error = publish(&invalid, b"PNG", None, &cancel).unwrap_err();
    assert_eq!(error.to_string(), "the still export requires a filename stem");
}

#[test]
fn a_file_used_as_the_parent_is_a_staging_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("blocker");
    fs::write(&file, b"kept").unwrap();
    let wanted = file.join("stone.png");
    let result = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|_, _| {
            panic!("staging failed before publication");
        },
    );
    assert!(result.is_err());
    assert_eq!(fs::read(&file).unwrap(), b"kept");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn two_legend_collisions_leave_only_the_third_pair() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let calls = Cell::new(0);
    let output = publish_with(
        &wanted, b"PNG", Some("optics"), &AtomicBool::new(false), &|stage, target| {
            let call = calls.get();
            calls.set(call + 1);
            if call < 2 {
                return Err(PublishError::for_test(io::ErrorKind::AlreadyExists.into(), stage));
            }
            stage.publish_new(target)
        },
    ).unwrap().unwrap();
    assert_eq!(output, dir.path().join("stone (3).png"));
    assert_eq!(calls.get(), 4);
    assert_pair(&output, b"PNG", b"optics");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[cfg(target_os = "linux")]
#[test]
fn export_stages_on_the_destination_volume_even_when_system_temp_is_elsewhere() {
    use std::os::unix::fs::MetadataExt;

    let temp_device = fs::metadata(std::env::temp_dir()).unwrap().dev();
    let second_volume = if let Some(configured) = std::env::var_os("PLEOCHROMA_TEST_EXPORT_VOLUME")
    {
        let path = PathBuf::from(configured);
        let attributes = fs::metadata(&path).expect("configured cross-volume test path must exist");
        assert!(
            attributes.is_dir() && attributes.dev() != temp_device,
            "PLEOCHROMA_TEST_EXPORT_VOLUME must be a directory on a separate filesystem"
        );
        path
    } else {
        let Some(path) = [Path::new("/dev/shm"), Path::new(".")]
            .into_iter()
            .find(|path| {
                fs::metadata(path)
                    .is_ok_and(|attributes| attributes.is_dir() && attributes.dev() != temp_device)
            })
        else {
            pleochroma_cut_test_support::skip::report(
                "export_stages_on_the_destination_volume_even_when_system_temp_is_elsewhere",
                "set PLEOCHROMA_TEST_EXPORT_VOLUME",
            );
            return;
        };
        path.to_path_buf()
    };
    let dir = tempfile::tempdir_in(second_volume).unwrap();
    let wanted = dir.path().join("stone.png");
    let output = publish_with(
        &wanted,
        b"PNG",
        Some("optics"),
        &AtomicBool::new(false),
        &|stage, target| {
            assert_eq!(
                fs::metadata(stage.path()).unwrap().dev(),
                fs::metadata(dir.path()).unwrap().dev()
            );
            stage.publish_new(target)
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(output, wanted);
    assert_pair(&output, b"PNG", b"optics");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
