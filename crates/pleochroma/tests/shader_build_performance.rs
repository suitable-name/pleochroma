//! Host build assembly costs for the selected CPU policy and the eager GPU policy.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{Write as _, stderr},
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use pleochroma_build::{
    shader_emit, shader_inputs, shader_output,
    source_hash::{FNV_OFFSET_BASIS, hash_input},
};

#[derive(Clone, Copy, Debug, Default)]
struct Allocation {
    live: usize,
    peak: usize,
    allocated: usize,
}

thread_local! {
    static ALLOCATIONS: Cell<Option<Allocation>> = const { Cell::new(None) };
}

fn record(old: usize, new: usize) {
    let _ = ALLOCATIONS.try_with(|slot| {
        if let Some(mut stats) = slot.get() {
            stats.live = stats.live.saturating_sub(old).saturating_add(new);
            stats.peak = stats.peak.max(stats.live);
            stats.allocated = stats.allocated.saturating_add(new);
            slot.set(Some(stats));
        }
    });
}

struct Probe;

// SAFETY: allocation requests go to System unchanged; the counters are thread local, take no
// locks and allocate no memory. Successful reallocations replace the previous live allocation.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwards the caller's layout.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(0, layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwards the caller's layout.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(0, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(layout.size(), 0);
        // SAFETY: forwards the allocation's matching pointer and layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: forwards the allocation's matching pointer, layout and requested size.
        let resized = unsafe { System.realloc(ptr, layout, new_size) };
        if !resized.is_null() {
            record(layout.size(), new_size);
        }
        resized
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

#[derive(Debug, Default)]
struct Work {
    input_reads: usize,
    input_bytes: usize,
    assembled_units: usize,
    assembled_bytes: usize,
    written_units: usize,
    written_bytes: usize,
}

#[derive(Debug)]
struct Sample {
    time_ns: u128,
    source: u64,
    hashes: (u64, u64),
    work: Work,
    alloc: Allocation,
}

fn exercise(shader_dir: &Path, out_dir: &Path, eager: bool) -> (u64, (u64, u64), Work) {
    let read_calls = Cell::new(0);
    let read_bytes = Cell::new(0);
    let read = |name: &str| {
        let contents = fs::read_to_string(shader_dir.join(name)).expect("fixture file reads");
        read_calls.set(read_calls.get() + 1);
        read_bytes.set(read_bytes.get() + contents.len());
        contents
    };
    let mut inputs: Vec<_> = shader_inputs::paths().collect();
    inputs.sort_unstable();
    let source = inputs.into_iter().fold(FNV_OFFSET_BASIS, |hash, name| {
        hash_input(hash, name, read(name).as_bytes())
    });
    let mut work = Work::default();
    let mut digests = BTreeMap::new();
    let report = shader_emit::generate(
        &read,
        &mut |name, source| {
            work.assembled_units += 1;
            work.assembled_bytes += source.len();
            digests.insert(name.to_owned(), shader_output::sha256(source.as_bytes()));
            if shader_output::write_if_changed(out_dir, name, &source).expect("unit writes") {
                work.written_units += 1;
                work.written_bytes += source.len();
            }
        },
        eager,
        "",
    )
    .expect("ordinary assembly");
    assert!(!report.diagnostic());
    assert_eq!(report.applied, [] as [(&str, usize); 0]);
    assert_eq!(digests.len(), work.assembled_units);
    work.input_reads = read_calls.get();
    work.input_bytes = read_bytes.get();
    (source, (report.event_hash, report.whitted_hash), work)
}

fn sample(shader_dir: &Path, out_dir: &Path, eager: bool) -> Sample {
    let start = Instant::now();
    ALLOCATIONS.set(Some(Allocation::default()));
    let (source, hashes, work) = exercise(shader_dir, out_dir, eager);
    let alloc = ALLOCATIONS
        .take()
        .expect("thread-local allocation probe armed");
    let time_ns = start.elapsed().as_nanos();
    assert_eq!(
        alloc.live, 0,
        "all build text and digest metadata were dropped"
    );
    Sample {
        time_ns,
        source,
        hashes,
        work,
        alloc,
    }
}

struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn output_dirs() -> (Temporary, PathBuf, PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "pleochroma-shader-cost-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("valid clock")
            .as_nanos(),
    ));
    fs::create_dir(&path).expect("isolated build directory");
    let temporary = Temporary(path);
    let eager = temporary.0.join("eager");
    let cpu = temporary.0.join("cpu");
    for out_dir in [&eager, &cpu] {
        fs::create_dir(out_dir).expect("fresh output directory");
    }
    (temporary, eager, cpu)
}

fn check_pair(cpu: &Sample, eager: &Sample, cold: bool) {
    assert_eq!(cpu.source, eager.source);
    assert_eq!(cpu.hashes, eager.hashes);
    assert!(cpu.work.input_reads < eager.work.input_reads);
    assert!(cpu.work.input_bytes < eager.work.input_bytes);
    assert_eq!(cpu.work.assembled_units, 0);
    assert_eq!(cpu.work.assembled_bytes, 0);
    assert_eq!(cpu.work.written_units, 0);
    assert_eq!(cpu.work.written_bytes, 0);
    assert_eq!(eager.work.assembled_units, 33);
    assert!(eager.work.assembled_bytes > 0);
    assert_eq!(eager.work.written_units, if cold { 33 } else { 0 });
    assert_eq!(
        eager.work.written_bytes,
        if cold { eager.work.assembled_bytes } else { 0 }
    );
    assert!(cpu.alloc.peak > 0);
    assert!(cpu.alloc.peak < eager.alloc.peak);
    assert!(cpu.alloc.allocated < eager.alloc.allocated);
}

#[test]
fn reports_cold_and_seven_warm_pairs_with_work_counters() {
    let shader_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    let control = "event_wavefront/00_common.wgsl";
    assert_eq!(
        fs::read_to_string(shader_dir.join(control)).expect("read source"),
        shader_inputs::embedded(control),
    );
    let (_temporary, eager_dir, cpu_dir) = output_dirs();
    let (cold_cpu, cold_eager) = (
        sample(&shader_dir, &cpu_dir, false),
        sample(&shader_dir, &eager_dir, true),
    );
    check_pair(&cold_cpu, &cold_eager, true);

    let mut eager_times = [0; 7];
    let mut cpu_times = [0; 7];
    for run in 0..7 {
        let (cpu, eager) = if run % 2 == 0 {
            (
                sample(&shader_dir, &cpu_dir, false),
                sample(&shader_dir, &eager_dir, true),
            )
        } else {
            let eager = sample(&shader_dir, &eager_dir, true);
            (sample(&shader_dir, &cpu_dir, false), eager)
        };
        check_pair(&cpu, &eager, false);
        assert_eq!(cpu.hashes, cold_cpu.hashes);
        cpu_times[run] = cpu.time_ns;
        eager_times[run] = eager.time_ns;
        writeln!(
            stderr().lock(),
            "warm pair {run}: CPU {cpu:?}, eager {eager:?}"
        )
        .expect("report warm work and measured allocation");
    }
    writeln!(
        stderr().lock(),
        "CPU {cold_cpu:?}, eager {cold_eager:?}; package source {}; device work 0; \
         warm (median, min, max, MAD) ns CPU {:?}, eager {:?}. Allocation measures requested live \
         heap bytes at allocator call boundaries, including backing capacity and excluding OS \
         allocator/page overhead.",
        pleochroma::SOURCE_HASH,
        summary(cpu_times),
        summary(eager_times),
    )
    .expect("report paired results");
}

fn summary(mut times: [u128; 7]) -> (u128, u128, u128, u128) {
    times.sort_unstable();
    let median = times[3];
    let mut deviations = times.map(|time| time.abs_diff(median));
    deviations.sort_unstable();
    (median, times[0], times[6], deviations[3])
}
