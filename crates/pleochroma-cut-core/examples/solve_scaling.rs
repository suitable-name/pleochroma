//! Timing tool: is the slowdown of a solve under full load the machine or the allocator?
//!
//! One solve of the 103-tier design takes several times as long when every thread of the
//! machine solves at once as it takes alone. This program separates the two suspects. It wraps
//! the system allocator in a counting allocator (which is why it is a program of its own and
//! not a test: the counter must not sit in the test binary), then, for the 12-tier round
//! brilliant and the 103-tier "CrackOtto-Step", prints
//!
//! - the solve alone: milliseconds, allocations and bytes of one solve;
//! - the same solve on 1, 2, 4, 8, 12 and 16 threads (up to the machine's count), every thread
//!   running the same number of solves;
//! - control A, the processor: a floating-point loop that allocates nothing and stays in a few
//!   registers, sized to take as long as one solve alone, on the same thread counts;
//! - control B, the allocator: the allocations of one solve (same count in each power-of-two
//!   size class, each block written once and freed), on the same thread counts.
//!
//! The solve is `Design::solve_with` with a default control, the entry the optimizer's
//! projection runs (`optimize/constrained.rs`). The counters only count while the program has
//! armed them, which it does for one single-threaded solve; in the timed runs the allocator
//! costs one relaxed load more than the system allocator, so the counters do not become a
//! contended cache line of their own.
//!
//! Run it with
//!
//! ```text
//! cargo run -p pleochroma-cut-core --release --example solve_scaling
//! ```
//!
//! It takes about one minute on a machine with 16 threads.

use pleochroma::geometry::meet_solver::SolveControl;
use pleochroma_cut_core::{Design, PreformSpec};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    path::Path,
    sync::{
        Barrier,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// The number of power-of-two size classes the allocator counts (`2^0` up to `2^63` bytes).
const CLASSES: usize = 64;
/// About how long each timed series of one thread count should take on one thread.
const TARGET: Duration = Duration::from_millis(500);
/// The most solves a thread runs in one timed run.
const MAX_REPS: usize = 400;
/// The most blocks of control B a thread holds at once.
const MAX_BATCH: usize = 256;
/// The most bytes of control B a thread holds at once (except one block above it).
const BATCH_BYTES: usize = 4 << 20;
/// The thread counts of the series, cut at the machine's.
const THREADS: [usize; 6] = [1, 2, 4, 8, 12, 16];

/// The allocator of this program: the system allocator, plus counters that run while armed.
struct Counting;

/// Whether the counters count.
static ARMED: AtomicBool = AtomicBool::new(false);
/// The number of allocations made while armed.
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
/// The number of bytes asked for while armed.
static BYTES: AtomicUsize = AtomicUsize::new(0);
/// The number of allocations made while armed, by `floor(log2(size))`.
static HISTOGRAM: [AtomicUsize; CLASSES] = [const { AtomicUsize::new(0) }; CLASSES];

/// Counts one allocation of `size` bytes when the counters are armed.
fn note(size: usize) {
    if ARMED.load(Relaxed) {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(size, Relaxed);
        HISTOGRAM[size.max(1).ilog2() as usize].fetch_add(1, Relaxed);
    }
}

// SAFETY: every method forwards to `System` with the arguments it was given; the counting
// before the call only touches atomics and never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which `System` shares.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` come from an earlier call of this allocator, which
        // forwarded to `System`.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        // SAFETY: the caller upholds `GlobalAlloc::realloc`'s contract, which `System` shares.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// What one solve asked the allocator for.
struct Counts {
    /// The number of allocations.
    allocs: usize,
    /// The bytes asked for.
    bytes: usize,
    /// `(size of the class, allocations)` for each class that was used; the size is the
    /// middle of the class, `1.5 * 2^k`.
    classes: Vec<(usize, usize)>,
}

/// Runs `unit` once with the counters armed and returns what it asked for.
fn count_one(unit: &(impl Fn() + Sync)) -> Counts {
    for slot in std::iter::once(&ALLOCS)
        .chain(std::iter::once(&BYTES))
        .chain(HISTOGRAM.iter())
    {
        slot.store(0, Relaxed);
    }
    ARMED.store(true, Relaxed);
    unit();
    ARMED.store(false, Relaxed);
    let classes = HISTOGRAM
        .iter()
        .enumerate()
        .filter_map(|(class, slot)| {
            let count = slot.load(Relaxed);
            let low = 1_usize << class;
            (count > 0).then_some((low + low / 2, count))
        })
        .collect();
    Counts {
        allocs: ALLOCS.load(Relaxed),
        bytes: BYTES.load(Relaxed),
        classes,
    }
}

/// How many times `unit` fits into `target`, from the time of one run, between `floor` and
/// `ceiling`.
fn reps_for(target: Duration, unit: Duration, floor: usize, ceiling: usize) -> usize {
    let fits = target.as_nanos() / unit.as_nanos().max(1);
    usize::try_from(fits)
        .unwrap_or(usize::MAX)
        .clamp(floor, ceiling)
}

/// The time of one run of `unit` on this thread.
fn time_one(unit: &(impl Fn() + Sync)) -> Duration {
    let start = Instant::now();
    unit();
    start.elapsed()
}

/// Runs `unit` `reps` times on each of `threads` threads that start together, and returns the
/// wall time per repetition in milliseconds.
fn run_parallel(threads: usize, reps: usize, unit: &(impl Fn() + Sync)) -> f64 {
    let barrier = Barrier::new(threads + 1);
    let started = thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                barrier.wait();
                for _ in 0..reps {
                    unit();
                }
            });
        }
        barrier.wait();
        Instant::now()
    });
    started.elapsed().as_secs_f64() * 1e3 / reps as f64
}

/// The thread counts to run: the list of [`THREADS`] up to the machine's count, and the
/// machine's own count when it lies between two of them and below the last.
fn thread_counts() -> Vec<usize> {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let mut counts: Vec<usize> = THREADS.into_iter().filter(|&t| t <= cores).collect();
    if cores < THREADS[THREADS.len() - 1] && !counts.contains(&cores) {
        counts.push(cores);
    }
    counts
}

/// Runs and prints one series: `unit` at every thread count, with `reps` repetitions per thread.
fn run_series(case: &str, series: &str, reps: usize, unit: &(impl Fn() + Sync)) {
    unit();
    let mut alone = f64::NAN;
    for threads in thread_counts() {
        let ms = run_parallel(threads, reps, unit);
        if threads == 1 {
            alone = ms;
        }
        let ratio = ms / alone;
        println!(
            "MEASURE LOAD case={case} series={series} threads={threads} reps={reps} \
             ms_per_unit={ms:.3} ratio={ratio:.3}"
        );
    }
}

/// A floating-point loop of `iters` rounds on eight independent chains held in registers:
/// no allocation, no memory traffic beyond a few bytes of stack.
fn fp_loop(iters: u64) -> f64 {
    let mut state = [1.0_f64; 8];
    for _ in 0..black_box(iters) {
        for (lane, value) in state.iter_mut().enumerate() {
            *value = value.mul_add(0.999_999, (lane as f64).mul_add(1e-3, 1.0));
        }
    }
    state.iter().sum()
}

/// How many rounds of [`fp_loop`] take about `target` on this thread.
fn calibrate_fp(target: Duration) -> u64 {
    let probe = 2_000_000_u64;
    black_box(fp_loop(probe));
    let start = Instant::now();
    black_box(fp_loop(probe));
    let took = start.elapsed().as_nanos().max(1);
    let iters = u128::from(probe) * target.as_nanos() / took;
    u64::try_from(iters).unwrap_or(u64::MAX).max(1)
}

/// Makes and frees the allocations `classes` describes (blocks of each class written once,
/// held in batches so the allocator sees a mix of allocations and frees).
fn allocation_unit(classes: &[(usize, usize)]) {
    for &(size, count) in classes {
        let batch = (BATCH_BYTES / size).clamp(1, MAX_BATCH);
        let mut left = count;
        while left > 0 {
            let take = left.min(batch);
            let blocks: Vec<Vec<u8>> = (0..take)
                .map(|_| {
                    let mut block = Vec::with_capacity(size);
                    block.resize(size, 1_u8);
                    block
                })
                .collect();
            black_box(&blocks);
            drop(blocks);
            left -= take;
        }
    }
}

/// Loads an `.asc` file of `tests/data` as a design with its meet structure, as the
/// optimizer's tests do.
fn load_design(file: &str) -> Design {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(file);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let schedule = pleochroma_formats::asc::parse_asc(&text)
        .unwrap_or_else(|error| panic!("{file} does not parse: {error}"));
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// Prints the three series of one design.
fn measure_case(case: &str, design: &Design) {
    let solve = || {
        let control = SolveControl::default();
        black_box(design.solve_with(&control).is_ok());
    };
    assert!(
        design.solve_with(&SolveControl::default()).is_ok(),
        "{case} does not solve"
    );
    solve();
    let counts = count_one(&solve);
    let one = time_one(&solve);
    let reps = reps_for(TARGET, one, 2, MAX_REPS);
    println!(
        "MEASURE LOAD case={case} tiers={} series=alone allocs_per_solve={} \
         bytes_per_solve={} reps={reps}",
        design.tiers.len(),
        counts.allocs,
        counts.bytes
    );
    let sizes: Vec<String> = counts
        .classes
        .iter()
        .map(|(size, count)| format!("{size}:{count}"))
        .collect();
    println!(
        "MEASURE LOAD case={case} series=sizes size_class_middle:allocations={}",
        sizes.join(",")
    );
    run_series(case, "solve", reps, &solve);
    let iters = calibrate_fp(one);
    run_series(case, "control_a_fp", reps, &|| {
        black_box(fp_loop(iters));
    });
    let unit_b = || allocation_unit(&counts.classes);
    unit_b();
    let reps_b = reps_for(TARGET, time_one(&unit_b), reps, MAX_REPS * 50);
    run_series(case, "control_b_alloc", reps_b, &unit_b);
}

fn main() {
    println!(
        "MEASURE LOAD how to read: ratio = milliseconds per unit at that thread count over the \
         same series on one thread; unit = one solve (series=solve), one floating-point loop \
         sized to take as long as one solve alone (control_a_fp, no allocation: the processor), \
         or the allocations of one solve made and freed (control_b_alloc: the allocator). A \
         solve ratio near control A's means the machine (frequency under load, two threads per \
         core, memory bandwidth); a solve ratio well above control A's with a high control B \
         ratio means the allocator. cores={}",
        thread::available_parallelism().map_or(1, usize::from)
    );
    for (case, file) in [
        ("rbc_445", "optimize_rbc_445.asc"),
        (
            "crackotto_step_103",
            "optimize_cost_probe_crackotto_step.asc",
        ),
    ] {
        measure_case(case, &load_design(file));
    }
}
