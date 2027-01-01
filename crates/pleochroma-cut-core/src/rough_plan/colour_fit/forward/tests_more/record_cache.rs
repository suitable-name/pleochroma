//! Tests of the disk cache and of the compression of the path records.

use super::*;

/// A stored trace comes back as a hit, and a file with a flipped byte, a short or empty
/// file, a wrong key or another version is ignored; the streamed file is the encoded one.
#[test]
fn cache_round_trip_and_corrupt_files_are_ignored() {
    let guard = TempDir::new("cache");
    let dir = guard.0.clone();
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    fixture.surfaces = SurfaceMap::frosted(0.1);
    fixture.options.samples = 16;
    let mut input: ForwardInput<'_> = fixture.input();
    input.cache_dir = Some(&dir);
    let never = AtomicBool::new(false);

    let first = trace_rig(&input, &never, &mut |_| {}).expect("trace");
    assert_eq!(first.stats.cache, CacheStatus::Stored);
    let key = cache::cache_key(&input);
    let path = cache::cache_path(&dir, key);
    assert!(path.exists());

    let second = trace_rig(&input, &never, &mut |_| {}).expect("cache hit");
    assert_eq!(second.stats.cache, CacheStatus::Hit);
    assert_eq!(first.views, second.views);
    assert_eq!(first.spectral, second.spectral);
    assert_eq!(first.stats.samples, second.stats.samples);

    // A flipped byte fails the checksum: the file is ignored and rewritten.
    let good = std::fs::read(&path).expect("read");
    let mut corrupt = good.clone();
    let middle = corrupt.len() / 2;
    corrupt[middle] ^= 0x5A;
    std::fs::write(&path, &corrupt).expect("write");
    assert!(cache::load(&dir, key).is_none());
    let third = trace_rig(&input, &never, &mut |_| {}).expect("retrace");
    assert_eq!(third.stats.cache, CacheStatus::Stored);
    assert_eq!(first.views, third.views);

    // Truncated, empty, wrong-key and wrong-version files are refused.
    assert!(cache::decode(&good[..good.len() - 9], key).is_none());
    assert!(cache::decode(&[], key).is_none());
    assert!(cache::decode(&good, key ^ 1).is_none());
    let mut old = good.clone();
    old[4] = 99;
    let body = old.len() - 8;
    let mut sum = cache::Fnv::new();
    sum.bytes(&old[..body]);
    old[body..].copy_from_slice(&sum.finish().to_le_bytes());
    assert!(
        cache::decode(&old, key).is_none(),
        "a file of another version is ignored even with a valid checksum"
    );
    assert!(cache::decode(&good, key).is_some());

    // The key follows the inputs.
    let mut other = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    other.surfaces = SurfaceMap::frosted(0.2);
    other.options.samples = 16;
    assert_ne!(
        cache::cache_key(&other.input()),
        key,
        "roughness is in the key"
    );
    // The streamed writer and the in-memory encoding are the same bytes, and the file on disk is
    // the same too.
    let mut streamed = Vec::new();
    cache::write_records(&mut streamed, &first, key).expect("a Vec takes the bytes");
    assert_eq!(streamed, cache::encode(&first, key));
    assert_eq!(std::fs::read(&path).expect("read"), streamed);
    assert_eq!(
        cache::decode(&streamed, key).expect("decodes").views,
        first.views
    );
}

/// The key follows the geometry of the zones and not their absorption: a re-fit that only
/// changes what the zones absorb must not trace again.
#[test]
fn the_cache_key_ignores_the_absorption_of_the_zones() {
    let position = DVec3::new(-60.0, 30.0, 20.0);
    let key_of = |zones: Option<pleochroma::optics::zoning::ZonedAbsorption>| {
        let mut fixture = cube_fixture(position, 1.5, 1.0);
        fixture.zones = zones;
        cache::cache_key(&fixture.input())
    };
    let base = bicolour();
    let mut other_absorption = base.clone();
    other_absorption.base = super::super::tests::absorb(0.9);
    other_absorption.zones[0].absorption = super::super::tests::absorb(0.7);
    other_absorption.follows_axis = true;
    assert_eq!(
        key_of(Some(base.clone())),
        key_of(Some(other_absorption)),
        "the absorption is not a key input"
    );
    let mut moved = base.clone();
    moved.zones[0].shape = pleochroma::optics::zoning::ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 1.0,
    };
    assert_ne!(
        key_of(Some(base.clone())),
        key_of(Some(moved)),
        "the geometry is"
    );
    assert_ne!(key_of(Some(base)), key_of(None));
}

/// Two stores of one key in one process write different temporary files: whatever order
/// they finish in, the file is a whole valid one and no temporary file is left.
#[test]
fn two_stores_of_one_key_do_not_share_a_temporary_file() {
    let guard = TempDir::new("two-stores");
    let fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    let records = fixture.trace();
    let key = 42;
    let (left, right) = std::thread::scope(|scope| {
        let a = scope.spawn(|| cache::store(&guard.0, key, &records));
        let b = scope.spawn(|| cache::store(&guard.0, key, &records));
        (a.join().expect("no panic"), b.join().expect("no panic"))
    });
    assert!(left || right, "at least one store lands");
    assert_eq!(
        cache::load(&guard.0, key).expect("a valid file").views,
        records.views
    );
    let leftovers = std::fs::read_dir(&guard.0)
        .expect("the directory exists")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .count();
    assert_eq!(leftovers, 0);
}

/// A hit marks the file as used now; a refused or a missing file is not touched.
#[test]
fn a_trace_that_is_used_counts_as_new() {
    let guard = TempDir::new("used");
    let dir = guard.0.clone();
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    fixture.surfaces = SurfaceMap::frosted(0.1);
    fixture.options.samples = 16;
    let mut input: ForwardInput<'_> = fixture.input();
    input.cache_dir = Some(&dir);
    let never = AtomicBool::new(false);
    let first = trace_rig(&input, &never, &mut |_| {}).expect("trace");
    assert_eq!(first.stats.cache, CacheStatus::Stored);
    let key = cache::cache_key(&input);
    let path = cache::cache_path(&dir, key);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let set_old = || {
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(old))
            .expect("an old time");
    };
    let modified = || {
        std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .expect("a time")
    };

    set_old();
    let second = trace_rig(&input, &never, &mut |_| {}).expect("cache hit");
    assert_eq!(second.stats.cache, CacheStatus::Hit);
    assert!(modified() > old, "a hit is a use");

    let mut bytes = std::fs::read(&path).expect("read");
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x5A;
    std::fs::write(&path, &bytes).expect("write");
    set_old();
    assert!(cache::load(&dir, key).is_none());
    assert_eq!(modified(), old, "a refused file keeps its time");
    assert!(cache::load(&dir, key ^ 1).is_none());
}

/// A file whose time cannot be set is still a hit.
#[test]
fn a_trace_that_cannot_be_marked_is_still_a_hit() {
    let guard = TempDir::new("unmarked");
    let fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    let records = fixture.trace();
    let key = 7;
    assert!(cache::store(&guard.0, key, &records));
    let path = cache::cache_path(&guard.0, key);
    let before = std::fs::metadata(&path).expect("metadata").permissions();
    let mut locked = before.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&path, locked).expect("read-only");
    let loaded = cache::load(&guard.0, key);
    // Writable again, so that the folder can be removed on every system.
    std::fs::set_permissions(&path, before).expect("writable again");
    assert_eq!(loaded.expect("a hit").views, records.views);
}

// ---------------------------------------------------------------------------------------------
// Compression
// ---------------------------------------------------------------------------------------------

fn random_records(count: usize, spread0: f64, spread1: f64) -> Vec<PathRecord> {
    use pleochroma::cast::f64_to_f32;
    let mut rng = Lcg(7);
    (0..count)
        .map(|_| PathRecord {
            lengths: [
                f64_to_f32(spread0.mul_add(rng.unit(), 4.0)),
                f64_to_f32(spread1.mul_add(rng.unit(), 1.0)),
                0.0,
                0.0,
                0.0,
            ],
            weight: f64_to_f32(0.2 + rng.unit()) / count as f32,
            // A color that follows the path (a panel gradient): red up, blue down, mean 1.
            chroma: {
                let tilt = (rng.unit() - 0.5) * 0.4;
                [f64_to_f32(1.0 + tilt), 1.0, f64_to_f32(1.0 - tilt)]
            },
        })
        .collect()
}

fn transmitted(records: &[PathRecord], alpha: [f64; 2]) -> f64 {
    records
        .iter()
        .map(|r| {
            let tau = alpha[1].mul_add(f64::from(r.lengths[1]), alpha[0] * f64::from(r.lengths[0]));
            f64::from(r.weight) * (-tau).exp()
        })
        .sum()
}

#[test]
fn compression_preserves_the_moments_and_bounds_the_transmittance_error() {
    let raw = random_records(600, 2.0, 0.2);
    let alpha_ref = 0.3_f64;
    let tolerance = pleochroma::cast::f64_to_f32(0.1 / alpha_ref);
    let mut work = raw.clone();
    let mut out = Vec::new();
    let mut scratch = CompressScratch::default();
    let extent = compress(&mut work, 16, tolerance, 2, &mut out, &mut scratch);
    assert!(out.len() <= 16 && out.len() > 1, "{} clusters", out.len());
    assert!(
        extent <= tolerance,
        "extent {extent} within the tolerance {tolerance}"
    );

    let weight = |records: &[PathRecord]| records.iter().map(|r| f64::from(r.weight)).sum::<f64>();
    let moment = |records: &[PathRecord], z: usize| {
        records
            .iter()
            .map(|r| f64::from(r.weight) * f64::from(r.lengths[z]))
            .sum::<f64>()
    };
    assert!((weight(&out) / weight(&raw) - 1.0).abs() < 1e-5);
    // The weight of every color channel is preserved as well.
    let channel = |records: &[PathRecord], c: usize| {
        records
            .iter()
            .map(|r| f64::from(r.weight) * f64::from(r.chroma[c]))
            .sum::<f64>()
    };
    for c in 0..3 {
        assert!(
            (channel(&out, c) / channel(&raw, c) - 1.0).abs() < 1e-5,
            "channel {c}"
        );
    }
    for z in 0..2 {
        assert!(
            (moment(&out, z) / moment(&raw, z) - 1.0).abs() < 1e-5,
            "zone {z}"
        );
    }
    for alpha in [[0.3, 0.1], [0.05, 0.3], [0.3, 0.0]] {
        let exact = transmitted(&raw, alpha);
        let approx = transmitted(&out, alpha);
        assert!(
            (approx / exact - 1.0).abs() < 5e-3,
            "alpha {alpha:?}: {approx} against {exact}"
        );
    }

    // The input order does not matter.
    let mut reversed: Vec<PathRecord> = raw.iter().rev().copied().collect();
    let mut again = Vec::new();
    compress(&mut reversed, 16, tolerance, 2, &mut again, &mut scratch);
    assert_eq!(out, again);
}

/// The buffers a call leaves in the scratch change nothing of the next call: compressing several
/// different inputs in turn through one scratch gives what a fresh scratch gives for each.
#[test]
fn compression_does_not_depend_on_what_the_scratch_held() {
    let mut shared = CompressScratch::default();
    for (count, spread0, spread1, max_records) in [
        (600, 2.0, 0.2, 16),
        (40, 0.5, 0.05, 4),
        (300, 3.0, 1.0, 8),
        (5, 1.0, 1.0, 16),
    ] {
        let raw = random_records(count, spread0, spread1);
        let mut fresh_out = Vec::new();
        let mut fresh_input = raw.clone();
        let fresh_extent = compress(
            &mut fresh_input,
            max_records,
            0.2,
            2,
            &mut fresh_out,
            &mut CompressScratch::default(),
        );
        let mut reused_out = Vec::new();
        let mut reused_input = raw;
        let reused_extent = compress(
            &mut reused_input,
            max_records,
            0.2,
            2,
            &mut reused_out,
            &mut shared,
        );
        assert_eq!(fresh_out, reused_out, "{count} records");
        assert_eq!(fresh_extent, reused_extent, "{count} records");
    }
}

#[test]
fn identical_paths_compress_to_one_record() {
    let record = PathRecord {
        lengths: [3.5, 0.0, 0.0, 0.0, 0.0],
        weight: 0.25,
        chroma: [1.0; 3],
    };
    let mut raw = vec![record; 40];
    let mut out = Vec::new();
    assert_eq!(
        compress(
            &mut raw,
            16,
            0.3,
            1,
            &mut out,
            &mut CompressScratch::default()
        ),
        0.0
    );
    assert_eq!(out.len(), 1);
    assert!((out[0].weight - 10.0).abs() < 1e-5);
    assert!((out[0].lengths[0] - 3.5).abs() < 1e-6);
    assert_eq!(out[0].chroma, [1.0; 3], "gray records stay exactly gray");
}
