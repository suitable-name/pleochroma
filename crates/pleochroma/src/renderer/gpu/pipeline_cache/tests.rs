use super::{
    CACHE_FOLDER, Shard, fresh_compiles_on_this_thread, needs_write, read_blob, shard_key,
    write_atomic, write_if_changed,
};
use crate::renderer::gpu::{
    compute::{self, PipelineSource, validate_compute_pipeline_in},
    test_support::{able_or_skip, context_or_skip},
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

fn scratch_dir() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "pleochroma-cache-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).expect("test directory");
    path
}

#[test]
fn shard_identity_includes_shader_entry_and_exact_overrides() {
    let base = shard_key("shader", "main", &[("B", 2.0), ("A", 1.0)]);
    assert_eq!(base, shard_key("shader", "main", &[("A", 1.0), ("B", 2.0)]));
    assert_ne!(
        base,
        shard_key("changed", "main", &[("B", 2.0), ("A", 1.0)])
    );
    assert_ne!(
        base,
        shard_key("shader", "other", &[("B", 2.0), ("A", 1.0)])
    );
    assert_ne!(base, shard_key("shader", "main", &[("B", 3.0), ("A", 1.0)]));
    assert_ne!(shard_key("ab", "c", &[]), shard_key("a", "bc", &[]));
    assert_ne!(
        shard_key("s", "m", &[("A", 0.0)]),
        shard_key("s", "m", &[("A", -0.0)])
    );
}

#[test]
fn a_shard_key_has_a_known_answer() {
    assert_eq!(
        shard_key("shader", "main", &[("A", 1.0)]),
        "a50f675ce4eb6a9235a716a496632eb1",
        "changing this invalidates every stored cache: bump the `wgpu31-v2` folder / version \
         prefix on purpose"
    );
}

/// The wgpu version requirement of `[workspace.dependencies]` in the root manifest.
fn workspace_wgpu_version() -> String {
    // Read at run time: a literal include would make the manifest text a source hash input.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let manifest = std::fs::read_to_string(path).expect("the workspace manifest");
    let line = manifest
        .lines()
        .find(|line| line.trim_start().starts_with("wgpu = "))
        .expect("the root manifest declares wgpu");
    let after = line
        .split("version = \"")
        .nth(1)
        .expect("the wgpu line names a version");
    after
        .split('"')
        .next()
        .expect("the version is quoted")
        .to_owned()
}

/// The shard key names the wgpu the workspace links (major.minor.patch) and the
/// cache folder its major version, so a cache written by another wgpu is never offered. Fails
/// on the names of another wgpu, such as `wgpu30.0.1` / `wgpu30-v2`.
#[test]
fn the_cache_key_and_folder_name_the_linked_wgpu() {
    let version = workspace_wgpu_version();
    let major = version.split('.').next().expect("a major version");
    assert_eq!(
        version.split('.').count(),
        3,
        "major.minor.patch: {version}"
    );
    assert!(
        super::CACHE_KEY_VERSION.contains(&format!("wgpu{version}-")),
        "the key {:?} must name wgpu {version}",
        super::CACHE_KEY_VERSION
    );
    assert!(
        super::CACHE_FOLDER.starts_with(&format!("wgpu{major}-")),
        "the folder {:?} must name wgpu {major}",
        super::CACHE_FOLDER
    );
}

/// The pipelines counted on this thread while `work` ran, and its result.
fn counted<T>(work: impl FnOnce() -> T) -> (u64, T) {
    let before = fresh_compiles_on_this_thread();
    let result = work();
    (fresh_compiles_on_this_thread() - before, result)
}

/// One shard's production load and save, with the driver's
/// data controlled. A miss is one fresh compile counted by the load, an identical reload none, an
/// equal-length changed blob one counted by the save, a save that fails still one, and its retry
/// one for the miss. Removing the production increment, or counting both miss and save, changes
/// one of these rises.
#[test]
fn a_shard_transaction_counts_each_compile_once() {
    let dir = scratch_dir();
    let path = dir.join("shard.bin");
    let open = || Shard::at(Some(path.clone()), "shard");

    let (rise, shard) = counted(open);
    assert_eq!(
        (rise, shard.loaded()),
        (1, None),
        "a miss, before the compile"
    );
    assert_eq!(
        counted(|| shard.save(b"driver data")).0,
        0,
        "not counted twice"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"driver data");

    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let (rise, shard) = counted(open);
    assert_eq!((rise, shard.loaded()), (0, Some(&b"driver data"[..])));
    assert_eq!(
        counted(|| shard.save(b"driver data")).0,
        0,
        "an identical reload"
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );

    assert_eq!(
        counted(|| shard.save(b"driver DATA")).0,
        1,
        "the same length"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"driver DATA");

    // The save fails: the path turns into a folder after the load.
    let shard = open();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(
        counted(|| shard.save(b"other bytes")).0,
        1,
        "it was compiled"
    );
    assert!(path.is_dir());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "no temporary file"
    );
    std::fs::remove_dir(&path).unwrap();

    let (rise, shard) = counted(open);
    assert_eq!((rise, shard.loaded()), (1, None), "the retry misses again");
    assert_eq!(counted(|| shard.save(b"other bytes")).0, 0);
    assert_eq!(std::fs::read(&path).unwrap(), b"other bytes");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The two production build paths, on a device with a pipeline
/// cache and a folder of the test's own. A build without a stored shard counts one and saves it,
/// a rebuild counts one exactly when the driver's data differs from the file, and a blob with a
/// broken header counts one and is replaced. The validated path saves only when published.
/// A build path that stops loading, counting or saving fails.
#[test]
fn the_production_pipeline_builds_load_count_and_save_their_shard() {
    const SHADER: &str = "@group(0) @binding(0) var<storage, read_write> out: array<u32>;\n\
         @compute @workgroup_size(1) fn main() { out[0] = 1u; }";
    const OTHER: &str = "@group(0) @binding(0) var<storage, read_write> out: array<u32>;\n\
         @compute @workgroup_size(1) fn main() { out[0] = 2u; }";
    let name = "the_production_pipeline_builds_load_count_and_save_their_shard";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let offers = ctx
        .device
        .features()
        .contains(wgpu::Features::PIPELINE_CACHE);
    if !able_or_skip(name, offers, "offers no pipeline cache") {
        return;
    }
    let info = ctx.adapter.get_info();
    let dir = scratch_dir();
    let adapter = wgpu::util::pipeline_cache_key(&info).expect("a device with a pipeline cache");
    let file_of = |source: &str| {
        dir.join(CACHE_FOLDER)
            .join(&adapter)
            .join(format!("{}.bin", shard_key(source, "main", &[])))
    };
    let build = || {
        compute::create_persisted_compute_pipeline_in(
            Some(&dir),
            &ctx.device,
            &info,
            "shard accounting",
            SHADER,
            "main",
            &[],
        )
    };

    let file = file_of(SHADER);
    assert_eq!(counted(build).0, 1, "no stored shard");
    let saved = std::fs::read(&file).expect("the build saved its shard");
    let rise = counted(build).0;
    let again = std::fs::read(&file).expect("the shard stays");
    assert_eq!(
        rise,
        u64::from(again != saved),
        "a rebuild from the stored shard"
    );

    let mut broken = again;
    for byte in broken.iter_mut().take(4) {
        *byte ^= 0xFF;
    }
    std::fs::write(&file, &broken).unwrap();
    assert_eq!(counted(build).0, 1, "the driver rejects the broken blob");
    assert_ne!(std::fs::read(&file).unwrap(), broken, "and it is replaced");

    let file = file_of(OTHER);
    let (rise, validated) = counted(|| {
        pollster::block_on(validate_compute_pipeline_in(
            Some(&dir),
            &ctx,
            Some(&info),
            PipelineSource {
                label: "shard accounting, validated",
                source: OTHER,
                entry: "main",
                constants: &[],
            },
        ))
    });
    let Ok(validated) = validated else {
        panic!("the validated build failed");
    };
    assert_eq!(rise, 1, "the miss is counted before publishing");
    assert!(!file.exists(), "an unpublished pipeline saves nothing");
    assert_eq!(counted(|| validated.publish()).0, 0);
    assert!(file.is_file(), "publishing saves the shard");
    std::fs::remove_dir_all(dir).unwrap();
}

/// An empty, oversized or missing blob is a miss; an unbounded read would return the nine
/// bytes of the oversized file.
#[test]
fn a_blob_is_read_within_its_bounds_only() {
    let dir = scratch_dir();
    let path = dir.join("blob.bin");
    std::fs::write(&path, b"").unwrap();
    assert!(read_blob(&path, 8).is_err(), "an empty file is a miss");
    std::fs::write(&path, [7u8; 8]).unwrap();
    assert_eq!(read_blob(&path, 8).unwrap(), vec![7u8; 8]);
    std::fs::write(&path, [7u8; 9]).unwrap();
    assert!(read_blob(&path, 8).is_err(), "an oversized file is a miss");
    assert!(read_blob(&dir.join("missing.bin"), 8).is_err());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn independent_variants_and_simultaneous_same_variant_writes_keep_complete_blobs() {
    let dir = scratch_dir();
    let path = dir.join("path-material.bin");
    let ray = dir.join("ray.bin");
    write_atomic(&path, b"original").expect("first write");
    write_atomic(&ray, b"ray pipeline").expect("different variant");
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for value in 0u8..8 {
            let (path, barrier) = (&path, &barrier);
            scope.spawn(move || {
                barrier.wait();
                write_atomic(path, &vec![value; 4096]).expect("concurrent atomic replacement");
            });
        }
    });
    let bytes = std::fs::read(&path).expect("complete cache");
    assert_eq!(bytes.len(), 4096);
    assert!(bytes.iter().all(|value| *value == bytes[0]));
    assert_eq!(std::fs::read(&ray).unwrap(), b"ray pipeline");
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        2,
        "no temporary files retained"
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(ray).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// A rename that fails leaves no `.tmp` file behind: without the cleanup the folder holds
/// two entries.
#[test]
fn failed_replacement_cleans_up_temporary_file() {
    let dir = scratch_dir();
    let destination = dir.join("directory-not-file.bin");
    std::fs::create_dir(&destination).unwrap();
    assert!(write_atomic(&destination, b"cache").is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir(destination).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// The sweep removes the day-old temporary file and keeps the recent one: a sweep that
/// ignores the age removes both.
#[test]
fn a_write_sweeps_only_the_stale_temporary_files() {
    let dir = scratch_dir();
    let stale = dir.join("shard.1.2.3.tmp");
    let young = dir.join("shard.4.5.6.tmp");
    for path in [&stale, &young] {
        std::fs::write(path, b"partial").unwrap();
    }
    let two_days = std::time::Duration::from_hours(48);
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - two_days)
        .unwrap();
    let path = dir.join("shard.bin");
    write_atomic(&path, b"driver data").unwrap();
    assert!(!stale.exists(), "a day-old temporary file is removed");
    assert!(
        young.exists(),
        "a recent temporary file may be a live writer's"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"driver data");
    std::fs::remove_file(young).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// An unchanged blob is not written again: a `needs_write` that always answers true makes
/// `write_if_changed` return true and changes the modified time.
#[test]
fn an_unchanged_blob_is_not_rewritten() {
    let dir = scratch_dir();
    let path = dir.join("shard.bin");
    write_atomic(&path, b"driver data").unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert!(!needs_write(Some(b"driver data"), b"driver data"));
    let written = write_if_changed(&path, Some(b"driver data"), b"driver data").unwrap();
    assert!(!written);
    assert_eq!(std::fs::read(&path).unwrap(), b"driver data");
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// A new blob and a blob that differs in length or in content only are written and read
/// back as the new bytes: a rule that compares lengths only fails the equal-length case.
#[test]
fn a_changed_or_new_blob_is_written() {
    let dir = scratch_dir();
    let path = dir.join("shard.bin");
    assert!(write_if_changed(&path, None, b"first").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    assert!(write_if_changed(&path, Some(b"first"), b"second, longer").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"second, longer");
    assert!(write_if_changed(&path, Some(b"second, longer"), b"second, other").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"second, other");
    // The same length with other bytes is a changed blob too: a rule that compares sizes only
    // skips this write and leaves the old bytes.
    assert!(write_if_changed(&path, Some(b"second, other"), b"second, ether").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"second, ether");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
