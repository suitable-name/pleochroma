use super::*;

fn pending(root: &Path, iteration: usize) -> tempfile::TempDir {
    let directory = begin(root).unwrap();
    let state = serde_json::json!({"iteration": iteration, "phase": "Training"});
    write_json_stamped(&directory.path().join("resume.json"), &state).unwrap();
    for file in REQUIRED_PAYLOADS
        .into_iter()
        .filter(|file| *file != "resume.json")
    {
        fs::write(
            directory.path().join(file),
            [u8::try_from(iteration).unwrap(); 16],
        )
        .unwrap();
    }
    directory
}

#[test]
fn publication_failure_preserves_a_discoverable_complete_generation() {
    for step in [
        Boundary::PayloadSync,
        Boundary::PayloadReadback,
        Boundary::InventoryWrite,
        Boundary::StageSync,
        Boundary::GenerationRename,
        Boundary::RootSync,
        Boundary::PointerWrite,
        Boundary::PointerSync,
        Boundary::PointerReplace,
        Boundary::PointerParentSync,
        Boundary::RetiredPrune,
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let pointer = root.join("latest.json");
        for iteration in [1, 2] {
            publish(
                &pending(root, iteration),
                root,
                &pointer,
                iteration,
                None,
                None,
            )
            .unwrap();
        }
        let old = read_optional_manifest(&pointer).unwrap().unwrap();
        let result = publish_at(
            &pending(root, 3),
            root,
            &pointer,
            3,
            None,
            None,
            &Fault(Some(step)),
        );
        let current = read_optional_manifest(&pointer).unwrap().unwrap();
        if matches!(step, Boundary::PointerParentSync | Boundary::RetiredPrune) {
            assert_eq!(current.iteration, 3);
            assert_eq!(current.previous.as_deref(), Some(old.generation.as_str()));
            assert_eq!(result.is_ok(), step == Boundary::RetiredPrune);
        } else {
            assert!(result.is_err());
            assert_eq!(current.generation, old.generation);
            assert_eq!(current.previous, old.previous);
        }
        verify(root, &current.bundle()).unwrap();
        verify(root, current.previous_bundle.as_ref().unwrap()).unwrap();
        assert!(root.join(old.previous.unwrap()).is_dir());
    }
}

#[test]
fn failed_fallback_promotion_leaves_prior_pointer_and_suspect_untouched() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    for iteration in [1, 2] {
        publish(
            &pending(root, iteration),
            root,
            &pointer,
            iteration,
            None,
            None,
        )
        .unwrap();
    }
    let old = read_optional_manifest(&pointer).unwrap().unwrap();
    let suspect = root.join(old.generation).join("replay.mpk");
    fs::write(&suspect, [0; 16]).unwrap();
    let initial = fs::read(&pointer).unwrap();
    let selection = select(root, &pointer, None).unwrap();
    for boundary in [Boundary::FallbackPromotion, Boundary::PointerReplace] {
        assert!(
            selection
                .activate_at(root, &pointer, None, &Fault(Some(boundary)))
                .is_err()
        );
        assert_eq!(fs::read(&pointer).unwrap(), initial);
        assert_eq!(fs::read(&suspect).unwrap(), [0; 16]);
    }
    selection.activate(root, &pointer, None).unwrap();
    assert_eq!(
        read_optional_manifest(&pointer).unwrap().unwrap().iteration,
        1
    );
    assert!(!suspect.exists());
}

#[test]
fn a_new_pointer_never_downgrades_a_missing_inventory_to_legacy() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    publish(&pending(root, 1), root, &pointer, 1, None, None).unwrap();
    let latest = read_optional_manifest(&pointer).unwrap().unwrap();
    fs::remove_file(root.join(latest.generation).join(INVENTORY)).unwrap();
    assert!(select(root, &pointer, None).is_err());
}

#[test]
fn legacy_hard_linked_twins_are_migrated_without_losing_the_earlier_copy() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let stable = root.join("latest.json");
    for _ in 0..2 {
        publish(&pending(root, 1), root, &stable, 1, None, None).unwrap();
    }
    let mut legacy = read_optional_manifest(&stable).unwrap().unwrap();
    legacy.inventory = None;
    let previous = legacy.previous_bundle.as_mut().unwrap();
    previous.inventory = None;
    let earlier = root.join(&previous.generation);
    let current = root.join(&legacy.generation);
    for directory in [&earlier, &current] {
        fs::remove_file(directory.join(INVENTORY)).unwrap();
    }
    fs::remove_file(current.join("replay.mpk")).unwrap();
    fs::hard_link(earlier.join("replay.mpk"), current.join("replay.mpk")).unwrap();
    let latest = legacy.bundle();
    assert!(!independent(root, &latest, legacy.previous_bundle.as_ref().unwrap()).unwrap());
    atomic_json(&stable, &legacy, None, &Fault::default()).unwrap();

    publish(&pending(root, 1), root, &stable, 1, None, None).unwrap();
    let migrated = read_optional_manifest(&stable).unwrap().unwrap();
    let retained = migrated.previous_bundle.as_ref().unwrap();
    assert_eq!(retained.generation, legacy.generation);
    assert!(earlier.is_dir());
    assert!(independent(root, &migrated.bundle(), retained).unwrap());
    fs::write(root.join(migrated.generation).join("replay.mpk"), [0; 16]).unwrap();
    assert_eq!(read_committed(root, &stable).unwrap(), current);
    assert_eq!(fs::read(earlier.join("replay.mpk")).unwrap(), [1; 16]);
}

#[test]
fn damaged_legacy_linked_pair_remains_untouched_when_no_generation_verifies() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let stable = root.join("latest.json");
    for _ in 0..2 {
        publish(&pending(root, 1), root, &stable, 1, None, None).unwrap();
    }
    let mut legacy = read_optional_manifest(&stable).unwrap().unwrap();
    legacy.inventory = None;
    let previous = legacy.previous_bundle.as_mut().unwrap();
    previous.inventory = None;
    let earlier = root.join(&previous.generation);
    let current = root.join(&legacy.generation);
    for directory in [&earlier, &current] {
        fs::remove_file(directory.join(INVENTORY)).unwrap();
    }
    fs::remove_file(current.join("trainer-model.bpk")).unwrap();
    fs::hard_link(
        earlier.join("trainer-model.bpk"),
        current.join("trainer-model.bpk"),
    )
    .unwrap();
    atomic_json(&stable, &legacy, None, &Fault::default()).unwrap();
    let pointer = fs::read(&stable).unwrap();
    fs::write(earlier.join("trainer-model.bpk"), [0; 16]).unwrap();
    assert!(publish(&pending(root, 1), root, &stable, 1, None, None).is_err());
    assert_eq!(fs::read(&stable).unwrap(), pointer);
    for directory in [&earlier, &current] {
        assert_eq!(
            fs::read(directory.join("trainer-model.bpk")).unwrap(),
            [0; 16]
        );
    }
}

/// P1-03: an interrupted legacy-twin migration before the pointer replacement is restartable.
#[test]
fn legacy_migration_interrupted_before_pointer_replacement_is_restartable() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let stable = root.join("latest.json");
    for _ in 0..2 {
        publish(&pending(root, 1), root, &stable, 1, None, None).unwrap();
    }
    let mut legacy = read_optional_manifest(&stable).unwrap().unwrap();
    legacy.inventory = None;
    let previous = legacy.previous_bundle.as_mut().unwrap();
    previous.inventory = None;
    let earlier = root.join(&previous.generation);
    let current = root.join(&legacy.generation);
    for directory in [&earlier, &current] {
        fs::remove_file(directory.join(INVENTORY)).unwrap();
    }
    fs::remove_file(current.join("replay.mpk")).unwrap();
    fs::hard_link(earlier.join("replay.mpk"), current.join("replay.mpk")).unwrap();
    atomic_json(&stable, &legacy, None, &Fault::default()).unwrap();
    let snapshot = |directory: &Path| -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().into_string().unwrap(),
                    fs::read(entry.path()).unwrap(),
                )
            })
            .collect()
    };
    let pointer = fs::read(&stable).unwrap();
    let earlier_before = snapshot(&earlier);
    let current_before = snapshot(&current);
    let interrupted = publish_at(
        &pending(root, 1),
        root,
        &stable,
        1,
        None,
        None,
        &Fault(Some(Boundary::PointerReplace)),
    );
    assert!(interrupted.is_err());
    assert_eq!(fs::read(&stable).unwrap(), pointer);
    assert_eq!(snapshot(&earlier), earlier_before);
    assert_eq!(snapshot(&current), current_before);
    publish(&pending(root, 1), root, &stable, 1, None, None).unwrap();
    let migrated = read_optional_manifest(&stable).unwrap().unwrap();
    let retained = migrated.previous_bundle.as_ref().unwrap();
    assert_eq!(retained.generation, legacy.generation);
    assert!(earlier.is_dir());
    assert!(independent(root, &migrated.bundle(), retained).unwrap());
    assert_eq!(snapshot(&earlier), earlier_before);
    assert_eq!(snapshot(&current), current_before);
}

/// P1-03: degraded redundancy of the retained generations is reported in the warnings.
#[test]
fn degraded_redundancy_is_reported() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    publish(&pending(root, 1), root, &pointer, 1, None, None).unwrap();
    let sole = read_optional_manifest(&pointer).unwrap().unwrap();
    let selection = select(root, &pointer, None).unwrap();
    let warnings = selection.activate(root, &pointer, None).unwrap();
    let expected = format!(
        "warning: {} has no independently verifiable fallback",
        sole.generation
    );
    assert!(warnings.contains(&expected), "{warnings:?}");
    publish(&pending(root, 2), root, &pointer, 2, None, None).unwrap();
    let latest = read_optional_manifest(&pointer).unwrap().unwrap();
    let fallback = latest.previous_bundle.as_ref().unwrap();
    fs::write(root.join(&fallback.generation).join("replay.mpk"), [0; 16]).unwrap();
    let selection = select(root, &pointer, None).unwrap();
    assert_eq!(selection.directory, root.join(&latest.generation));
    let warnings = selection.activate(root, &pointer, None).unwrap();
    let degraded = format!(
        "warning: recovery redundancy is degraded for {}",
        latest.generation
    );
    assert!(warnings.contains(&degraded), "{warnings:?}");
}

/// P1-03: a quarantine that cannot move the damaged generation still returns Ok and preserves it.
#[test]
fn quarantine_failure_preserves_suspect_and_returns_ok() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    for iteration in [1, 2] {
        publish(
            &pending(root, iteration),
            root,
            &pointer,
            iteration,
            None,
            None,
        )
        .unwrap();
    }
    let old = read_optional_manifest(&pointer).unwrap().unwrap();
    let suspect = root.join(&old.generation);
    fs::write(suspect.join("replay.mpk"), [0; 16]).unwrap();
    let aside = root.join(format!("damaged-{}", old.generation));
    fs::create_dir(&aside).unwrap();
    fs::write(aside.join("earlier evidence"), b"kept").unwrap();
    let selection = select(root, &pointer, None).unwrap();
    let warnings = selection.activate(root, &pointer, None).unwrap();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("recovered iteration 1")),
        "{warnings:?}"
    );
    assert!(suspect.is_dir());
    assert_eq!(fs::read(suspect.join("replay.mpk")).unwrap(), [0; 16]);
    assert_eq!(fs::read(aside.join("earlier evidence")).unwrap(), b"kept");
    assert_eq!(
        read_optional_manifest(&pointer).unwrap().unwrap().iteration,
        1
    );
}

/// P1-03: transient I/O errors and unsupported inventory schemas stay hard errors instead of
/// triggering the corruption fallback.
#[test]
fn transient_io_error_and_unsupported_schema_are_not_corruption() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    for iteration in [1, 2] {
        publish(
            &pending(root, iteration),
            root,
            &pointer,
            iteration,
            None,
            None,
        )
        .unwrap();
    }
    let latest = read_optional_manifest(&pointer).unwrap().unwrap();
    let inventory = root.join(&latest.generation).join(INVENTORY);
    let original_inventory = fs::read(&inventory).unwrap();
    let mut unsupported: serde_json::Value = serde_json::from_slice(&original_inventory).unwrap();
    unsupported["schema"] = serde_json::json!(2);
    fs::write(&inventory, serde_json::to_vec(&unsupported).unwrap()).unwrap();
    let before = fs::read(&pointer).unwrap();
    let error = select(root, &pointer, None).err().unwrap().to_string();
    assert!(
        error.contains("unsupported recovery inventory schema"),
        "{error}"
    );
    assert_eq!(fs::read(&pointer).unwrap(), before);
    assert!(root.join(&latest.generation).is_dir());
    assert!(!root.join(format!("damaged-{}", latest.generation)).exists());
    fs::write(&inventory, &original_inventory).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let payload = root.join(&latest.generation).join("replay.mpk");
        fs::set_permissions(&payload, fs::Permissions::from_mode(0o000)).unwrap();
        let outcome = select(root, &pointer, None);
        fs::set_permissions(&payload, fs::Permissions::from_mode(0o644)).unwrap();
        let Err(error) = outcome else {
            panic!("an unreadable payload must not select a generation");
        };
        assert!(
            error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied),
            "{error}"
        );
        assert_eq!(fs::read(&pointer).unwrap(), before);
        assert!(root.join(&latest.generation).is_dir());
        assert!(!root.join(format!("damaged-{}", latest.generation)).exists());
    }
}

/// P1-04: a legacy manifest ignores a stray inventory.json in its generation directory.
#[test]
fn legacy_generation_with_a_stray_inventory_is_still_accepted() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let pointer = root.join("latest.json");
    publish(&pending(root, 1), root, &pointer, 1, None, None).unwrap();
    let mut legacy = read_optional_manifest(&pointer).unwrap().unwrap();
    let generation = root.join(&legacy.generation);
    assert!(generation.join(INVENTORY).is_file());
    legacy.inventory = None;
    legacy.previous_bundle = None;
    atomic_json(&pointer, &legacy, None, &Fault::default()).unwrap();
    let bytes = fs::read(&pointer).unwrap();
    let selection = select(root, &pointer, None).unwrap();
    assert_eq!(selection.directory, generation);
    assert_eq!(fs::read(&pointer).unwrap(), bytes);
    assert!(generation.join(INVENTORY).is_file());
    let warnings = selection.activate(root, &pointer, None).unwrap();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("no independently verifiable fallback")),
        "{warnings:?}"
    );
}
