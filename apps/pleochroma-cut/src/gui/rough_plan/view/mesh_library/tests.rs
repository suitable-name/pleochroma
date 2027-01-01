use super::*;

/// The six planes of an axis-aligned box `[-hx, hx] x [-hy, hy] x [-hz, hz]`.
fn box_planes(half: DVec3) -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, half.x),
        (DVec3::NEG_X, half.x),
        (DVec3::Y, half.y),
        (DVec3::NEG_Y, half.y),
        (DVec3::Z, half.z),
        (DVec3::NEG_Z, half.z),
    ]
}

/// The same box turned by `degrees` about y and moved by `shift`.
fn turned_box(half: DVec3, degrees: f64, shift: DVec3) -> Vec<(DVec3, f64)> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |v: DVec3| {
        DVec3::new(
            v.x.mul_add(cos, v.z * sin),
            v.y,
            (-v.x).mul_add(sin, v.z * cos),
        )
    };
    box_planes(half)
        .into_iter()
        .map(|(n, m)| {
            let turned = turn(n);
            (turned, m + turned.dot(shift))
        })
        .collect()
}

/// The placement is the one stored with the mesh, also after the design changed or went away.
#[test]
fn the_placement_is_not_read_again_after_the_design_changed() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let library = MeshLibrary::new(Arc::new(Mutex::new(db)));
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::new(0.7, 0.2, -0.4));
    let (mesh, solved) = solve_design(&planes, &[]).expect("a box closes");
    library.preload(7, mesh, solved, 1);
    let placement = library.placement(7).expect("the mesh's own placement");
    assert_eq!(placement.centre_units, solved.centre_units);
    assert_eq!(placement.width_dir, solved.width_dir);
}

/// The stamps of every cached design are checked in one batch, and a design whose library
/// row is gone loses its mesh and its placement together.
#[test]
fn a_vanished_design_loses_its_mesh_and_placement_together() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let library = MeshLibrary::new(Arc::new(Mutex::new(db)));
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 0.0, DVec3::ZERO);
    let (mesh, solved) = solve_design(&planes, &[]).expect("a box closes");
    for id in [7, 8] {
        library.preload(id, mesh.clone(), solved, 1);
    }
    library.refresh(PlanStamp {
        epoch: 1,
        designs: 2,
    });
    assert_eq!(library.cache.ids(), [] as [i64; 0]);
    assert!(library.cache.loaded_revisions().is_empty());
}

/// A library on an empty vault whose loader solves a box for every id and counts its calls.
/// The centre of a placement names the design and the call that solved it, the stamp is the id.
fn counting_library() -> (MeshLibrary, Arc<std::sync::atomic::AtomicUsize>) {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&loads);
    let library = MeshLibrary::with_loader(
        Arc::new(Mutex::new(db)),
        move |id| -> Result<Option<LoadedDesign>, ()> {
            let nth = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 0.0, DVec3::ZERO);
            let (mesh, mut placement) = solve_design(&planes, &[]).expect("a box closes");
            placement.centre_units = [id as f64, nth as f64, 0.0];
            Ok(Some(LoadedDesign {
                mesh,
                placement,
                stamp: Some(id),
            }))
        },
    );
    (library, loads)
}

/// How many designs the cache of `library` has room for.
fn room_of(library: &MeshLibrary) -> usize {
    library.cache.state.lock().expect("unpoisoned").room
}

/// Loads an empty mesh for design `id`.
fn load_empty(cache: &MeshCache, id: i64) {
    cache
        .get_or_load(id, || -> Result<Option<DesignMesh>, ()> {
            Ok(Some(DesignMesh { facets: Vec::new() }))
        })
        .expect("loaded");
}

fn sorted_ids(cache: &MeshCache) -> Vec<i64> {
    let mut ids = cache.ids();
    ids.sort_unstable();
    ids
}

#[test]
fn a_plan_with_more_designs_than_usual_is_solved_once() {
    let (library, loads) = counting_library();
    let count = || loads.load(std::sync::atomic::Ordering::SeqCst);
    library.refresh(PlanStamp {
        epoch: 1,
        designs: 80,
    });
    assert_eq!(room_of(&library), 80);
    for _walk in 0..2 {
        for id in 1..=80 {
            library.mesh(id).expect("a box");
        }
    }
    assert_eq!(count(), 80);
    assert_eq!(library.cache.ids().len(), 80);

    library.refresh(PlanStamp {
        epoch: 1,
        designs: 200,
    });
    library.mesh(81).expect("a box");
    assert_eq!(room_of(&library), 80, "the same epoch changes nothing");
    assert_eq!(library.cache.ids().len(), 80);

    library.refresh(PlanStamp {
        epoch: 2,
        designs: 5,
    });
    assert_eq!(room_of(&library), USUAL_ROOM);
    assert!(library.cache.ids().len() <= USUAL_ROOM);
}

#[test]
fn the_room_shrinks_by_dropping_the_least_used() {
    let set_room = |cache: &MeshCache, room| cache.state.lock().expect("unpoisoned").room = room;
    let evict = |cache: &MeshCache, pinned| {
        cache
            .state
            .lock()
            .expect("unpoisoned")
            .evict_to_cap(pinned)
    };

    let cache = MeshCache::default();
    set_room(&cache, 80);
    for id in 1..=80 {
        load_empty(&cache, id);
    }
    load_empty(&cache, 1);
    set_room(&cache, 64);
    assert_eq!(evict(&cache, Some(2)), (3..=18).collect::<Vec<i64>>());
    let ids = sorted_ids(&cache);
    assert_eq!(ids.len(), 64);
    assert!(ids.contains(&1) && ids.contains(&2));

    // A slot under way stays.
    let cache = MeshCache::default();
    set_room(&cache, 3);
    for id in 1..=3 {
        load_empty(&cache, id);
    }
    let slot = Arc::clone(&cache.state.lock().expect("unpoisoned").slots[&1]);
    set_room(&cache, 2);
    let held = slot.lock().expect("unpoisoned");
    assert_eq!(evict(&cache, Some(3)), [2]);
    drop(held);
    assert_eq!(sorted_ids(&cache), [1, 3]);

    // A cache that fits keeps everything.
    assert_eq!(evict(&cache, None), [] as [i64; 0]);
    assert_eq!(sorted_ids(&cache), [1, 3]);

    let cache = MeshCache::default();
    set_room(&cache, 80);
    for id in 1..=80 {
        load_empty(&cache, id);
    }
    cache.set_room(64);
    assert_eq!(sorted_ids(&cache), (17..=80).collect::<Vec<i64>>());
}

#[test]
fn a_slot_whose_loader_panicked_makes_room_like_any_other() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let first_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&first_calls);
    let library = MeshLibrary::with_loader(
        Arc::new(Mutex::new(db)),
        move |id| -> Result<Option<LoadedDesign>, ()> {
            if id == 1 {
                let before = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                assert!(before > 0, "the first load of design 1 panics");
            }
            let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 0.0, DVec3::ZERO);
            let (mesh, placement) = solve_design(&planes, &[]).expect("a box closes");
            Ok(Some(LoadedDesign {
                mesh,
                placement,
                stamp: Some(id),
            }))
        },
    );
    let broken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| library.mesh(1)));
    assert!(broken.is_err());
    let last = i64::try_from(USUAL_ROOM + 1).expect("fits i64");
    for id in 2..=last {
        library.mesh(id).expect("a box");
    }
    assert_eq!(library.cache.ids().len(), USUAL_ROOM);
    assert!(!library.cache.ids().contains(&1));
    assert!(library.mesh(1).is_ok());
    assert_eq!(first_calls.load(std::sync::atomic::Ordering::SeqCst), 2);
}

/// The solved-mesh cache keeps at most `USUAL_ROOM` designs and evicts the least
/// recently *used* one, so an ask for a cached old design makes it the newest again.
/// Loading one more past the bound evicts the oldest design together with its stamp and its
/// placement, while the touched one stays cached; the evicted design is solved again (with
/// a new placement) when it is asked for.
#[test]
fn the_solved_mesh_cache_evicts_the_least_recently_used_design_past_its_bound() {
    let (library, loads) = counting_library();
    let cap = USUAL_ROOM;
    let cap_i64 = i64::try_from(cap).expect("the cap fits i64");
    let count = || loads.load(std::sync::atomic::Ordering::SeqCst);
    for id in 1..=cap_i64 {
        library.mesh(id).expect("a box");
    }
    assert_eq!(library.cache.ids().len(), cap, "within the bound");
    assert_eq!(count(), cap);

    // A hit on an old design touches it: id 1 becomes the newest in the access order,
    // without being solved again.
    library.mesh(1).expect("still cached");
    assert_eq!(count(), cap, "a cached design was not solved again");

    // One design past the bound evicts the least recently used one (id 2, not the touched
    // id 1), with its stamp and placement.
    let newest = cap_i64 + 1;
    library.mesh(newest).expect("a box");
    assert_eq!(library.cache.ids().len(), cap, "bounded");
    assert!(!library.cache.ids().contains(&2), "the oldest was evicted");
    assert!(!library.cache.loaded_revisions().contains_key(&2));
    assert!(
        library.cache.ids().contains(&1),
        "the touched design stayed"
    );
    assert_eq!(library.cache.loaded_revisions().get(&1), Some(&Some(1)));
    assert_eq!(
        library
            .placement(1)
            .expect("the touched design's placement")
            .centre_units,
        [1.0, 0.0, 0.0],
        "the touched design keeps its placement"
    );
    assert!(
        library.cache.ids().contains(&cap_i64),
        "the old newest stayed"
    );
    assert!(library.cache.loaded_revisions().contains_key(&newest));
    // The newest design is still cached: a second ask reads nothing.
    library.mesh(newest).expect("still cached");
    assert_eq!(count(), cap + 1, "the newest design was kept");

    // Asking for the evicted design solves it again and stores its new placement.
    library.mesh(2).expect("a box");
    assert_eq!(count(), cap + 2, "the evicted design was solved again");
    let placement = library.placement(2).expect("the re-solved placement");
    assert_eq!(placement.centre_units[1], (cap + 1) as f64, "placed again");
    assert_eq!(library.cache.ids().len(), cap);
    assert!(
        !library.cache.ids().contains(&3),
        "now the next oldest went"
    );
}

#[test]
fn a_cached_mesh_is_loaded_once_and_dropped_by_remove() {
    let cache = MeshCache::default();
    let loads = std::sync::atomic::AtomicUsize::new(0);
    let load = || -> Result<Option<DesignMesh>, ()> {
        loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Some(DesignMesh { facets: Vec::new() }))
    };
    let first = cache.get_or_load(5, load).expect("loaded");
    let second = cache.get_or_load(5, load).expect("cached");
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
    // Another design is another slot.
    cache.get_or_load(6, load).expect("loaded");
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 2);
    // After a remove the design is read again, and the old mesh is not handed out.
    cache.remove(5);
    let third = cache.get_or_load(5, load).expect("reloaded");
    assert!(!Arc::ptr_eq(&first, &third));
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 3);
    // The other design was not touched, and both have a slot.
    let mut ids = cache.ids();
    ids.sort_unstable();
    assert_eq!(ids, vec![5, 6]);
    cache.get_or_load(6, load).expect("still cached");
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 3);
}

#[test]
fn an_absent_design_is_remembered_as_gone_but_a_failed_read_is_not_and_reads_unreadable() {
    let cache = MeshCache::default();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let absent = || -> Result<Option<DesignMesh>, ()> {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(None)
    };
    assert_eq!(cache.get_or_load(1, absent).err(), Some(MeshMiss::Gone));
    assert_eq!(cache.get_or_load(1, absent).err(), Some(MeshMiss::Gone));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let failing = || -> Result<Option<DesignMesh>, ()> {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(())
    };
    assert_eq!(
        cache.get_or_load(2, failing).err(),
        Some(MeshMiss::Unreadable)
    );
    assert_eq!(
        cache.get_or_load(2, failing).err(),
        Some(MeshMiss::Unreadable)
    );
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "the failed read was tried twice"
    );
    // A later successful read fills the slot.
    let ok = || -> Result<Option<DesignMesh>, ()> { Ok(Some(DesignMesh { facets: Vec::new() })) };
    assert!(cache.get_or_load(2, ok).is_ok());
}

#[test]
fn two_threads_asking_for_one_design_load_it_once() {
    let cache = MeshCache::default();
    let loads = std::sync::atomic::AtomicUsize::new(0);
    let meshes: Vec<Arc<DesignMesh>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    cache
                        .get_or_load(9, || -> Result<Option<DesignMesh>, ()> {
                            loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(20));
                            Ok(Some(DesignMesh { facets: Vec::new() }))
                        })
                        .expect("loaded")
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("no panic"))
            .collect()
    });
    assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(meshes.iter().all(|m| Arc::ptr_eq(m, &meshes[0])));
}

#[test]
fn a_load_under_way_during_a_remove_cannot_refill_the_cache() {
    let cache = MeshCache::default();
    let stale = cache
        .get_or_load(3, || -> Result<Option<DesignMesh>, ()> {
            // The design is edited (and its slot dropped) while it loads.
            cache.remove(3);
            Ok(Some(DesignMesh { facets: Vec::new() }))
        })
        .expect("the old asker still gets its mesh");
    let fresh = cache
        .get_or_load(3, || -> Result<Option<DesignMesh>, ()> {
            Ok(Some(DesignMesh { facets: Vec::new() }))
        })
        .expect("reloaded");
    assert!(!Arc::ptr_eq(&stale, &fresh), "the stale mesh was not kept");
}
