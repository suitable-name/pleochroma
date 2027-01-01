//! Native work and timing evidence for the affine reach and indexed search trials.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::BTreeMap,
    hint::black_box,
    io::{self, Write},
    sync::atomic::AtomicBool,
    time::Instant,
};

use crate::{
    color::body_color::{Illuminant, body_colors},
    optics::chromophore::{
        Atmosphere, ChromophoreCatalogue, ColorRecipe, FermiInput, SolveRequest, SolveResult,
        TreatmentPolicy,
        fermi::{CoDopantMove, co_dopant_towards, natural_ef},
        resolve, solve_physics_with,
    },
};

#[derive(Clone, Copy, Default)]
struct Counters {
    allocs: usize,
    live: usize,
    peak: usize,
    charge_trials: usize,
    neutrality_solves: usize,
    forward_trials: usize,
    /// The bisection of the neutrality solve in progress: its trials so far and its bracket.
    in_solve: bool,
    step: usize,
    lo: f64,
    hi: f64,
    /// Trials inside a solve that are not the bisection's next point.
    wasted_trials: usize,
    most_trials_in_a_solve: usize,
    /// Charge evaluations outside every neutrality solve.
    direct_trials: usize,
    /// Grid searches, and the allocations they made outside the forward model.
    in_grid: bool,
    grid_calls: usize,
    grid_allocs: usize,
    controls: Controls,
}

/// The negative controls of the budget tests.
#[derive(Clone, Copy, Default)]
struct Controls {
    /// One more charge trial per neutrality solve.
    redundant_trial: bool,
    /// One more buffer per grid search.
    redundant_grid_buffer: bool,
}

thread_local! {
    static COST: Cell<Option<Counters>> = const { Cell::new(None) };
    static REFERENCE: Cell<bool> = const { Cell::new(false) };
}

pub(in crate::optics::chromophore) fn reference() -> bool {
    REFERENCE.get()
}

/// Counts one charge evaluation and, inside a neutrality solve, holds it against bisection:
/// the two gap ends, then the midpoint of the bracket the earlier signs leave.
pub(in crate::optics::chromophore) fn count_charge(ef: f64, net: f64) {
    record(|stats| {
        stats.charge_trials = stats.charge_trials.saturating_add(1);
        if !stats.in_solve {
            stats.direct_trials = stats.direct_trials.saturating_add(1);
            return;
        }
        match stats.step {
            0 => {
                stats.wasted_trials += usize::from(ef != 0.0);
                stats.lo = ef;
            }
            1 => {
                stats.wasted_trials += usize::from(ef <= stats.lo);
                stats.hi = ef;
            }
            _ => {
                let middle = f64::midpoint(stats.lo, stats.hi);
                let useful = ef.to_bits() == middle.to_bits() && stats.lo < ef && ef < stats.hi;
                stats.wasted_trials += usize::from(!useful);
                if net > 0.0 {
                    stats.lo = ef;
                } else {
                    stats.hi = ef;
                }
            }
        }
        stats.step += 1;
        stats.most_trials_in_a_solve = stats.most_trials_in_a_solve.max(stats.step);
    });
}

/// One neutrality solve, open while this value lives.
pub(in crate::optics::chromophore) struct SolveScope;

impl SolveScope {
    pub(in crate::optics::chromophore) fn enter() -> Self {
        record(|stats| {
            stats.neutrality_solves = stats.neutrality_solves.saturating_add(1);
            stats.in_solve = true;
            stats.step = 0;
        });
        Self
    }
}

impl Drop for SolveScope {
    fn drop(&mut self) {
        record(|stats| stats.in_solve = false);
    }
}

pub(in crate::optics::chromophore) fn redundant_trial() -> bool {
    COST.get()
        .is_some_and(|stats| stats.controls.redundant_trial)
}

pub(in crate::optics::chromophore) fn redundant_grid_buffer() -> bool {
    COST.get()
        .is_some_and(|stats| stats.controls.redundant_grid_buffer)
}

pub(in crate::optics::chromophore) fn enter_grid() {
    record(|stats| {
        stats.grid_calls += 1;
        stats.in_grid = true;
    });
}

pub(in crate::optics::chromophore) fn grid_phase(counting: bool) {
    record(|stats| stats.in_grid = counting);
}

pub(in crate::optics::chromophore) fn count_forward() {
    record(|stats| stats.forward_trials = stats.forward_trials.saturating_add(1));
}

fn record(change: impl FnOnce(&mut Counters)) {
    let _ = COST.try_with(|cost| {
        if let Some(mut stats) = cost.get() {
            change(&mut stats);
            cost.set(Some(stats));
        }
    });
}

fn allocation(stats: &mut Counters, added: usize, freed: usize) {
    stats.allocs = stats.allocs.saturating_add(1);
    stats.grid_allocs += usize::from(stats.in_grid);
    stats.live = stats.live.saturating_sub(freed).saturating_add(added);
    stats.peak = stats.peak.max(stats.live);
}

struct Probe;

#[global_allocator]
static ALLOCATOR: Probe = Probe;

// SAFETY: the methods forward every pointer and layout unchanged to System.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: GlobalAlloc's caller supplies a valid allocation layout.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(|stats| allocation(stats, layout.size(), 0));
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: GlobalAlloc's caller supplies a valid allocation layout.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(|stats| allocation(stats, layout.size(), 0));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(|stats| stats.live = stats.live.saturating_sub(layout.size()));
        // SAFETY: GlobalAlloc's caller supplies the original allocation and layout.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: GlobalAlloc's caller supplies the original allocation and valid new size.
        let changed = unsafe { System.realloc(ptr, layout, size) };
        if !changed.is_null() {
            record(|stats| allocation(stats, size, layout.size()));
        }
        changed
    }
}

/// The allocations of the calling thread while this value lives, for the tests of other
/// modules (this file owns the test binary's allocator).
pub struct AllocationScope(Option<Counters>);

impl AllocationScope {
    pub fn enter() -> Self {
        Self(COST.replace(Some(Counters::default())))
    }

    /// The allocations counted since the scope was entered; ends the scope.
    pub fn finish(self) -> usize {
        let allocations = COST.get().map_or(0, |stats| stats.allocs);
        drop(self);
        allocations
    }
}

impl Drop for AllocationScope {
    fn drop(&mut self) {
        COST.set(self.0);
    }
}

#[derive(Clone, Copy)]
struct Sample {
    time_ns: u128,
    counters: Counters,
}

struct Measurement;

impl Drop for Measurement {
    fn drop(&mut self) {
        REFERENCE.set(false);
        COST.set(None);
    }
}

fn sample<T>(control: bool, operation: &impl Fn() -> T) -> (T, Sample) {
    sample_from(Counters::default(), control, operation)
}

/// [`sample`] starting from `counters`, which carry the negative-control switches.
fn sample_from<T>(counters: Counters, control: bool, operation: &impl Fn() -> T) -> (T, Sample) {
    let scope = Measurement;
    COST.set(Some(counters));
    REFERENCE.set(control);
    let start = Instant::now();
    let result = black_box(operation());
    let time_ns = start.elapsed().as_nanos();
    let counters = COST.get().unwrap();
    drop(scope);
    (result, Sample { time_ns, counters })
}

fn report(
    out: &mut impl Write,
    case: &str,
    name: &str,
    cold: Sample,
    warm: &[Sample; 7],
) -> io::Result<()> {
    let mut times = warm.map(|sample| sample.time_ns);
    let mut sorted = times;
    sorted.sort_unstable();
    let median = sorted[3];
    let span = (sorted[0], sorted[6]);
    let original = times;
    for value in &mut times {
        *value = value.abs_diff(median);
    }
    times.sort_unstable();
    let warm_allocs = warm.map(|sample| sample.counters.allocs);
    let warm_peaks = warm.map(|sample| sample.counters.peak);
    let warm_trials = warm.map(|sample| sample.counters.charge_trials);
    let warm_forward_trials = warm.map(|sample| sample.counters.forward_trials);
    writeln!(
        out,
        "{case} {name} cold_ns={} cold_allocs={} cold_peak_bytes={} cold_charge_trials={} cold_forward_trials={} \
         warm_ns={original:?} median_ns={median} range_ns={span:?} mad_ns={} \
         warm_allocs={warm_allocs:?} warm_peak_bytes={warm_peaks:?} warm_charge_trials={warm_trials:?} \
         warm_forward_trials={warm_forward_trials:?}",
        cold.time_ns,
        cold.counters.allocs,
        cold.counters.peak,
        cold.counters.charge_trials,
        cold.counters.forward_trials,
        times[3],
    )
}

fn paired<T>(
    out: &mut impl Write,
    name: &str,
    operation: impl Fn() -> T,
    verify: impl Fn(&T, &T),
) -> io::Result<()> {
    let (control, reference_cold) = sample(true, &operation);
    let (current, current_cold) = sample(false, &operation);
    verify(&control, &current);
    drop((control, current));
    let warm: [(Sample, Sample); 7] = std::array::from_fn(|pair| {
        let ((control, reference), (current, optimized)) = if pair.is_multiple_of(2) {
            let current = sample(false, &operation);
            (sample(true, &operation), current)
        } else {
            (sample(true, &operation), sample(false, &operation))
        };
        verify(&control, &current);
        assert!(
            optimized.counters.charge_trials <= reference.counters.charge_trials
                && optimized.counters.allocs <= reference.counters.allocs
                && (optimized.counters.charge_trials < reference.counters.charge_trials
                    || optimized.counters.allocs < reference.counters.allocs),
            "{name}: optimized work did not decrease",
        );
        (reference, optimized)
    });
    report(
        out,
        name,
        "reference",
        reference_cold,
        &warm.map(|pair| pair.0),
    )?;
    report(out, name, "current", current_cold, &warm.map(|pair| pair.1))
}

/// The affine co-dopant reach costs at most the natural neutrality solve plus two per
/// candidate co-dopant (the bound check and the verification of the direct answer), while the
/// bisection reference costs at least 52 (its 60-step bisection stops early only when the
/// interval is one ulp wide, after 52 halvings). Both conditions must hold (an OR of the
/// two would set no budget).
#[test]
fn affine_co_dopant_reach_stays_within_its_neutrality_solve_budget() {
    let cat = ChromophoreCatalogue::global();
    let host = cat.host("corundum").unwrap();
    let inventory = BTreeMap::from([("Ni".to_owned(), 5.0)]);
    let growth = FermiInput {
        atmosphere: Atmosphere::Oxidizing,
        ..FermiInput::default()
    };
    let reach = || co_dopant_towards(host, &inventory, &growth, &[], 3.3, &|_| true).unwrap();
    let (current, optimized) = sample(false, &reach);
    let (control, reference) = sample(true, &reach);
    assert_eq!(
        current.co_dopant.as_ref().map(|c| c.element.clone()),
        control.co_dopant.as_ref().map(|c| c.element.clone()),
    );
    let candidates = host
        .fermi
        .as_ref()
        .unwrap()
        .elements
        .iter()
        .filter(|e| e.co_dopant)
        .count();
    assert_eq!(
        current.co_dopant.as_ref().map(|c| c.element.as_str()),
        Some("Mg")
    );
    let budget = 1 + 2 * candidates;
    assert!(
        optimized.counters.neutrality_solves <= budget,
        "affine reach used {} neutrality solves, budget {budget}",
        optimized.counters.neutrality_solves,
    );
    assert!(
        reference.counters.neutrality_solves >= 52,
        "the bisection reference used only {} neutrality solves",
        reference.counters.neutrality_solves,
    );
    assert!(optimized.counters.charge_trials < reference.counters.charge_trials);

    // An absolute trial budget beside the reference comparison. A solve is
    // two gap ends and a bisection; below a 16 eV gap, adjacent f64 levels above 1 eV are at
    // most 57 halvings apart. Each candidate adds one direct evaluation at the target.
    assert!(host.fermi.as_ref().unwrap().band_gap_ev < 16.0);
    let trial_budget = budget * (2 + 57) + candidates;
    let work = optimized.counters;
    assert_eq!(work.wasted_trials, 0, "every trial narrows the bracket");
    assert!(work.most_trials_in_a_solve <= 2 + 57);
    assert!(work.direct_trials <= candidates);
    assert!(
        work.charge_trials <= trial_budget,
        "{} charge trials, budget {trial_budget}",
        work.charge_trials,
    );

    // Negative control: one redundant trial per solve leaves the answer and is caught.
    let redundant = Counters {
        controls: Controls {
            redundant_trial: true,
            ..Controls::default()
        },
        ..Counters::default()
    };
    let (same, padded) = sample_from(redundant, false, &reach);
    assert_eq!(
        same.co_dopant.as_ref().map(|c| c.ppma.to_bits()),
        current.co_dopant.as_ref().map(|c| c.ppma.to_bits()),
    );
    assert_eq!(
        padded.counters.charge_trials,
        work.charge_trials + work.neutrality_solves
    );
    assert!(padded.counters.wasted_trials >= work.neutrality_solves);
}

/// The grid fills one reused amounts buffer; the reference path allocates a vector per
/// grid point, so the current path allocates strictly less for the same forward trials.
/// The grid's returned buffer is only scratch: every consumer refills it from `u` before
/// it reads it, so the unfilled reference buffer is not read.
#[test]
fn grid_reuses_its_amounts_buffer() {
    let cat = ChromophoreCatalogue::global();
    let growth = FermiInput {
        atmosphere: Atmosphere::Oxidizing,
        ..FermiInput::default()
    };
    let mut mixture = ColorRecipe::new("corundum", cat.data_version);
    for (element, amount) in [("Ni", 35.0), ("Cr", 0.22), ("Fe", 70.0)] {
        assert!(mixture.set_amount(element, amount));
    }
    mixture.fermi = Some(growth);
    let tensor = resolve(&mixture, cat).unwrap().0;
    let lab = body_colors(&tensor, 12.0, Illuminant::D65).unpolarised.lab;
    let locks = [("Fe".to_owned(), 70.0)];
    let cancel = AtomicBool::new(false);
    let request = SolveRequest {
        fermi: Some(growth),
        locked: &locks,
        max_evals: 4_000,
        max_items: 1,
        ..SolveRequest::new("corundum", lab, 12.0)
    };
    let solve = || drop(solve_physics_with(cat, &request, &cancel));
    let ((), optimized) = sample(false, &solve);
    let ((), reference) = sample(true, &solve);
    assert_eq!(
        optimized.counters.forward_trials,
        reference.counters.forward_trials
    );
    // The absolute grid budget. A grid owns four buffers (the point, the
    // best point, the amounts and the indices) and reuses them for every point.
    let grids = optimized.counters.grid_calls;
    assert!(grids > 0, "the fixture searches a grid");
    assert_eq!(optimized.counters.grid_allocs, 4 * grids);
    assert!(reference.counters.grid_allocs >= 4 * grids + super::GRID_POINTS[0]);
    // Negative control: a second amounts buffer per grid is one over the budget each time.
    let redundant = Counters {
        controls: Controls {
            redundant_grid_buffer: true,
            ..Controls::default()
        },
        ..Counters::default()
    };
    let ((), padded) = sample_from(redundant, false, &solve);
    assert_eq!(padded.counters.grid_calls, grids);
    assert_eq!(padded.counters.grid_allocs, 5 * grids);
    assert_eq!(
        padded.counters.forward_trials,
        optimized.counters.forward_trials
    );
    // The reference allocates one vector per grid point of the one-item grid.
    let saved = reference
        .counters
        .allocs
        .saturating_sub(optimized.counters.allocs);
    assert!(
        saved >= super::GRID_POINTS[0],
        "current {} allocations, reference {}, expected at least {} fewer",
        optimized.counters.allocs,
        reference.counters.allocs,
        super::GRID_POINTS[0],
    );
}

#[test]
#[ignore = "explicit native paired solver cost evidence"]
fn chromophore_solver_cost_control() -> io::Result<()> {
    let cat = ChromophoreCatalogue::global();
    let host = cat.host("corundum").unwrap();
    let inventory = BTreeMap::from([("Ni".to_owned(), 5.0)]);
    let growth = FermiInput {
        atmosphere: Atmosphere::Oxidizing,
        ..FermiInput::default()
    };
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "chromophore_cost cpu_only=true target={} debug_assertions={} pairs=7 \
        cold=first_invocation_per_control peak=calling_thread_requested_live_bytes",
        std::env::consts::ARCH,
        cfg!(debug_assertions),
    )?;
    paired(
        &mut out,
        "nickel_3_3_ev",
        || co_dopant_towards(host, &inventory, &growth, &[], 3.3, &|_| true).unwrap(),
        |reference: &CoDopantMove, optimized: &CoDopantMove| {
            let expected = reference.co_dopant.as_ref().unwrap();
            let actual = optimized.co_dopant.as_ref().unwrap();
            assert_eq!(expected.element, actual.element);
            assert!((actual.ppma - expected.ppma).abs() <= 1e-8 * expected.ppma.max(1.0));
            let mut rebuilt = inventory.clone();
            rebuilt.insert(actual.element.clone(), actual.amount);
            let held = natural_ef(host, &rebuilt, &growth, &[]).unwrap();
            assert!((held - 3.3).abs() <= 1e-10);
        },
    )?;
    let mut mixture = ColorRecipe::new("corundum", cat.data_version);
    for (element, amount) in [("Ni", 35.0), ("Cr", 0.22), ("Fe", 70.0), ("Ti", 55.0)] {
        assert!(mixture.set_amount(element, amount));
    }
    mixture.fermi = Some(growth);
    let tensor = resolve(&mixture, cat).unwrap().0;
    let lab = body_colors(&tensor, 12.0, Illuminant::D65).unpolarised.lab;
    let locks = [("Fe".to_owned(), 70.0)];
    let cancel = AtomicBool::new(false);
    let request = SolveRequest {
        fermi: Some(growth),
        locked: &locks,
        max_evals: 4_000,
        max_items: 3,
        ..SolveRequest::new("corundum", lab, 12.0)
    };
    paired(
        &mut out,
        "mixed_corundum",
        || solve_physics_with(cat, &request, &cancel).unwrap(),
        |reference: &SolveResult, optimized: &SolveResult| {
            assert_eq!(reference.reachable, optimized.reachable);
            assert_eq!(reference.capped, optimized.capped);
            assert_eq!(reference.recipe.amount("Fe"), optimized.recipe.amount("Fe"));
            assert_eq!(reference.recipe.treatments, optimized.recipe.treatments);
            assert!(reference.delta_e.is_finite() && optimized.delta_e.is_finite());
            assert!((reference.delta_e - optimized.delta_e).abs() <= 1e-5);
            assert!(optimized.evals > 1 && optimized.evals <= 6 * request.max_evals);
        },
    )?;
    writeln!(
        out,
        "mixed_corundum max_evals_per_search={} max_free_items={} path_mm={}",
        request.max_evals, request.max_items, request.ref_path_mm
    )?;
    dynamic_treatment_cost(&mut out)
}

fn dynamic_treatment_cost(out: &mut impl Write) -> io::Result<()> {
    let cat = ChromophoreCatalogue::global();
    let locks = [("Fe".to_owned(), 100.0)];
    let treatments = ["gamma_irradiation".to_owned()];
    let mut recipe = ColorRecipe::new("quartz", cat.data_version);
    recipe.reference_path_mm = 5.0;
    recipe.treatments = treatments.to_vec();
    assert!(recipe.set_amount("Fe", 100.0));
    assert!(recipe.set_amount("Al", 50.0));
    let tensor = resolve(&recipe, cat).unwrap().0;
    let lab = body_colors(&tensor, 5.0, Illuminant::D65).unpolarised.lab;
    let req = SolveRequest {
        locked: &locks,
        treatments: TreatmentPolicy::Allow(&treatments),
        max_items: 1,
        max_evals: 2_000,
        ..SolveRequest::new("quartz", lab, 5.0)
    };
    let cancel = AtomicBool::new(false);
    paired(
        out,
        "irradiated_quartz",
        || solve_physics_with(cat, &req, &cancel).unwrap(),
        |reference, current| {
            assert!(current.reachable && current.delta_e < 1e-3);
            assert_eq!(current.recipe.treatments, treatments);
            assert_eq!(current.recipe, reference.recipe);
            assert_eq!(current.evals, reference.evals);
        },
    )?;
    writeln!(
        out,
        "irradiated_quartz max_evals={} max_free_items={} path_mm={}",
        req.max_evals, req.max_items, req.ref_path_mm
    )
}
