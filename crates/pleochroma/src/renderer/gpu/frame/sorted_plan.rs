//! The sorted wavefront's plan: the process switch and the settings, the pool and queue layout
//! constants, the arm and decline types, and the slot and round arithmetic.
//!
//! The kernels, buffers and dispatch that use them are in [`super::sorted`].

#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

#[cfg(not(target_arch = "wasm32"))]
use crate::renderer::{
    buffers::{EwHit, EwRayChan, EwRayCore},
    gpu::MEGAKERNEL_STORAGE_BUFFERS,
};

#[cfg(not(target_arch = "wasm32"))]
use super::{GpuPipelineKind, material_class};

/// The process switch, read once (see [`sorted_requested`]).
///
/// Native only: the browser build has no process environment.
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SWITCH: &str = "PLEOCHROMA_SORTED";

/// Bytes in a MiB.
pub(super) const MIB: u64 = 1024 * 1024;

/// The pool, in MiB, that `PLEOCHROMA_SORTED=1` asks for.
pub(super) const DEFAULT_POOL_MIB: u64 = 256;

/// The smallest pool, in MiB, the switch takes.
const MIN_POOL_MIB: u64 = 16;

/// The largest pool, in MiB, the switch takes.
const MAX_POOL_MIB: u64 = 4096;

/// Storage buffers a transport kernel binds: the megakernel's, the three ray records, the queues
/// and the counters.
#[cfg(not(target_arch = "wasm32"))]
const SORTED_STORAGE_BUFFERS: u32 = MEGAKERNEL_STORAGE_BUFFERS + 5;

/// Buffers a transport kernel binds in all (`TRANSPORT_SLOTS` of [`super::sorted`]).
#[cfg(not(target_arch = "wasm32"))]
const SORTED_TOTAL_BUFFERS: u32 = 22;

/// Queue regions per slot (`SW_QUEUES` of `shaders/sorted_queues.wgsl`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_QUEUES: usize = 14;

/// Words of the counter buffer (`SW_COUNTERS`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_COUNTERS: usize = 34;

/// Indirect argument triples (`SW_INDIRECTS`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_INDIRECTS: usize = 7;

/// The front kernel's triple (`SW_I_FRONT`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_I_FRONT: usize = 0;

/// The first arm kernel's triple (`SW_I_ARM`); the arms follow in [`SortedArm::ALL`] order.
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_I_ARM: usize = 1;

/// The drain's triple (`SW_I_DRAIN`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_I_DRAIN: usize = 6;

/// The `SwParams` flag that counts and checksums every finished path (`SW_FLAG_CHECK`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SW_FLAG_CHECK: u32 = 1;

/// Bytes of one ray slot: its three records and its place in every queue (712).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const SLOT_BYTES: usize = size_of::<EwRayCore>()
    + size_of::<EwRayChan>()
    + size_of::<EwHit>()
    + SW_QUEUES * size_of::<u32>();

/// The most slots: a 64-wide indirect dispatch addresses at most 65,535 workgroups.
#[cfg(not(target_arch = "wasm32"))]
pub(super) const MAX_POOL_SLOTS: usize = 65_535 * 64;

/// Rounds per tuple and slot that [`rounds_for`] plans while the pool is refilled. A path holds
/// its slot for one round per bounce: about 3 rounds on average (2.9 to 3.8 at 32 bounces), and 5
/// to 7 for the stone's own rays, which dominate a frame the stone fills. A round planned beyond
/// the need costs a few empty dispatches; a tuple a short plan leaves unstarted goes to the drain.
#[cfg(not(target_arch = "wasm32"))]
const ROUNDS_PER_TUPLE: usize = 8;

/// The most bounces that the rounds [`rounds_for`] plans after the last refill cover (one round
/// per bounce, plus the round of the first front half); a longer bounce cap leaves its longest
/// paths to the drain.
#[cfg(not(target_arch = "wasm32"))]
const TAIL_ROUNDS_MAX: u32 = 32;

/// The most rounds one chunk encodes; the drain finishes the rest.
#[cfg(not(target_arch = "wasm32"))]
pub(super) const MAX_ROUNDS: u32 = 1024;

/// The sorted wavefront's settings while it is on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SortedSettings {
    /// The pool budget in bytes: the ray records and the queue entries of every slot.
    pub pool_bytes: u64,
    /// At most this many slots; `None` plans them from the budget and the device. Present in
    /// the unit tests and with the `gpu-self-test` feature.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub pool_slots: Option<usize>,
    /// Exactly this many rounds before the drain; `None` plans them from the chunk, the pool
    /// and the bounce cap. Present in the unit tests and with the `gpu-self-test` feature.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub rounds: Option<u32>,
    /// Counts and checksums every finished path, read back by the tests. Present in the unit
    /// tests and with the `gpu-self-test` feature.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub check: bool,
}

impl SortedSettings {
    /// On with a pool budget of `pool_bytes`, the slots and rounds planned, no checks.
    #[must_use]
    pub const fn with_pool(pool_bytes: usize) -> Self {
        Self::with_budget(pool_bytes as u64)
    }

    pub(super) const fn with_budget(pool_bytes: u64) -> Self {
        Self {
            pool_bytes,
            #[cfg(any(test, feature = "gpu-self-test"))]
            pool_slots: None,
            #[cfg(any(test, feature = "gpu-self-test"))]
            rounds: None,
            #[cfg(any(test, feature = "gpu-self-test"))]
            check: false,
        }
    }
}

/// A renderer's switch of the sorted wavefront.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SortedSwitch {
    /// Follows `PLEOCHROMA_SORTED` ([`sorted_requested`]).
    #[default]
    Process,
    /// Off, whatever the variable says.
    Off,
    /// On with these settings, whatever the variable says.
    On(SortedSettings),
}

/// How far a chunk engine's buffer (the sorted pool, the staged survivor records) grows past
/// the work that asked for it.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum PoolGrowth {
    /// In steps of the engine's growth unit, so a run of slightly larger chunks grows once.
    Stepped,
    /// To exactly the work at hand: a warm-up of one pixel allocates room for one pixel, and a
    /// production chunk that comes later grows the buffer against its own demonstrated work.
    Exact,
}

/// The pool budget in bytes that `value`, the content of `PLEOCHROMA_SORTED`, asks for; `None`
/// keeps the sorted wavefront off.
///
/// Unset, empty or `0`: off. `1`: on with a pool of 256 MiB. A whole number from 16 to 4096: on
/// with a pool of that many MiB. Anything else: off.
///
/// A requested budget can exceed the host word size. The planner applies the device and
/// dispatch limits to the slot count before narrowing, so a 4096 MiB request works on 32-bit hosts.
#[must_use]
pub fn sorted_requested(value: Option<&str>) -> Option<u64> {
    let text = value.map(str::trim)?;
    match text {
        "" | "0" => None,
        "1" => Some(DEFAULT_POOL_MIB * MIB),
        _ => text
            .parse::<u64>()
            .ok()
            .filter(|mib| (MIN_POOL_MIB..=MAX_POOL_MIB).contains(mib))
            .map(|mib| mib * MIB),
    }
}

/// The process's pool budget (`PLEOCHROMA_SORTED`), read once; the first read logs it or warns
/// about a value the switch does not take.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn process_sorted() -> Option<u64> {
    static POOL: OnceLock<Option<u64>> = OnceLock::new();
    *POOL.get_or_init(|| {
        let value = std::env::var(SWITCH).ok();
        let pool = sorted_requested(value.as_deref());
        log_switch(value.as_deref(), pool);
        pool
    })
}

/// The one line [`process_sorted`] logs.
#[cfg(not(target_arch = "wasm32"))]
fn log_switch(value: Option<&str>, pool: Option<u64>) {
    if let Some(bytes) = pool {
        tracing::info!(
            target: "pleochroma_cut::render_bench",
            "sorted wavefront on ({SWITCH}): a ray pool of {} MiB; adaptive passes, the path \
             cache's passes, the optics tables, the stone shadow and the legacy wavefront keep \
             their engines",
            bytes / MIB
        );
        return;
    }
    if let Some(text) = value
        .map(str::trim)
        .filter(|text| !text.is_empty() && *text != "0")
    {
        tracing::warn!(
            target: "pleochroma_cut::render_bench",
            "{SWITCH}={text} is not 0, 1 or a pool of {MIN_POOL_MIB} to {MAX_POOL_MIB} MiB: the \
             sorted wavefront stays off"
        );
    }
}

/// The arm kernels, one per arm of the bounce text (`ARM_FROSTED` 1 to `ARM_GENERIC` 5).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum SortedArm {
    /// The frosted (ground) finish.
    Frosted,
    /// Total internal reflection.
    Tir,
    /// The entry into a uniaxial stone.
    UniEntry,
    /// A uniaxial stone from inside: partial reflection and exit.
    UniInternal,
    /// Isotropic and biaxial reflection and refraction.
    Generic,
}

#[cfg(not(target_arch = "wasm32"))]
impl SortedArm {
    /// Every arm, in kernel order.
    pub(super) const ALL: [Self; 5] = [
        Self::Frosted,
        Self::Tir,
        Self::UniEntry,
        Self::UniInternal,
        Self::Generic,
    ];

    /// The kernel's entry point.
    pub(super) const fn entry_point(self) -> &'static str {
        match self {
            Self::Frosted => "sw_arm_frosted",
            Self::Tir => "sw_arm_tir",
            Self::UniEntry => "sw_arm_uni_entry",
            Self::UniInternal => "sw_arm_uni_internal",
            Self::Generic => "sw_arm_generic",
        }
    }

    /// The arm's place in the queue and indirect tables: its number in the bounce text minus 1.
    pub(super) const fn index(self) -> usize {
        match self {
            Self::Frosted => 0,
            Self::Tir => 1,
            Self::UniEntry => 2,
            Self::UniInternal => 3,
            Self::Generic => 4,
        }
    }
}

/// The arm kernels a pipeline of `class` dispatches: every arm its rays can be filed for. An
/// isotropic class never has an anisotropic ray and a biaxial class never takes a uniaxial arm
/// (`MATERIAL_CLASS` folds both in `transport_hoist_ray_constants`), the rule the event
/// wavefront's `kernels::arms_for` relies on too; the frosted arm is in every list, because a
/// ground facet or the abraded edge can choose it in any scene.
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sorted_arms(class: u32) -> Vec<SortedArm> {
    let kind = class & material_class::KIND_MASK;
    if kind == material_class::UNIAXIAL || kind == material_class::GENERIC {
        SortedArm::ALL.to_vec()
    } else {
        vec![SortedArm::Frosted, SortedArm::Tir, SortedArm::Generic]
    }
}

/// Why a chunk the switch gives to the sorted wavefront runs on another engine.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum SortedDecline {
    /// The legacy compacting wavefront is selected.
    LegacyWavefront,
    /// The class uses the optics lookup tables.
    OpticsTables,
    /// The scene has a stone shadow or a tray reflection on the tray.
    TrayVariant,
    /// The device binds too few buffers per shader stage.
    DeviceLimits,
    /// The device cannot dispatch indirectly.
    NoIndirectDispatch,
    /// An adaptive (live-tile) pass.
    AdaptivePass,
}

#[cfg(not(target_arch = "wasm32"))]
impl SortedDecline {
    /// The decline's bit in the renderer's record of logged declines.
    pub(super) const fn bit(self) -> u32 {
        match self {
            Self::LegacyWavefront => 1,
            Self::OpticsTables => 2,
            Self::TrayVariant => 4,
            Self::DeviceLimits => 8,
            Self::NoIndirectDispatch => 16,
            Self::AdaptivePass => 32,
        }
    }

    /// The reason, for the log line.
    pub(super) fn reason(self) -> String {
        match self {
            Self::LegacyWavefront => "the legacy wavefront is selected".to_string(),
            Self::OpticsTables => {
                "the optics lookup tables are on, and the sorted kernels have no table variant yet"
                    .to_string()
            }
            Self::TrayVariant => "the scene has a stone shadow or tray reflection, and the \
                 sorted kernels have no tray variant yet"
                .to_string(),
            Self::DeviceLimits => format!(
                "the device binds fewer than {SORTED_STORAGE_BUFFERS} storage buffers \
                 ({SORTED_TOTAL_BUFFERS} buffers in all) per shader stage"
            ),
            Self::NoIndirectDispatch => "the device cannot dispatch indirectly".to_string(),
            Self::AdaptivePass => {
                "adaptive passes run on the megakernel's live kernels".to_string()
            }
        }
    }
}

/// The first reason a chunk of `class` cannot run sorted with the pipeline kind `kind` on a
/// device with `limits` that can (`indirect`) or cannot dispatch indirectly; `None` when it can.
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub(super) const fn sorted_decline(
    kind: GpuPipelineKind,
    class: u32,
    limits: &wgpu::Limits,
    indirect: bool,
) -> Option<SortedDecline> {
    if matches!(kind, GpuPipelineKind::Wavefront) {
        Some(SortedDecline::LegacyWavefront)
    } else if material_class::uses_optics_tables(class) {
        Some(SortedDecline::OpticsTables)
    } else if material_class::uses_tray_variant(class) {
        Some(SortedDecline::TrayVariant)
    } else if limits.max_storage_buffers_per_shader_stage < SORTED_STORAGE_BUFFERS
        || limits.max_buffers_and_acceleration_structures_per_shader_stage < SORTED_TOTAL_BUFFERS
    {
        Some(SortedDecline::DeviceLimits)
    } else if indirect {
        None
    } else {
        Some(SortedDecline::NoIndirectDispatch)
    }
}

/// One chunk's schedule.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct SortedPlan {
    /// The chunk's tuples.
    pub(super) tuples: usize,
    /// The slots of the pool it uses.
    pub(super) slots: usize,
    /// The rounds before the drain.
    pub(super) rounds: u32,
    /// `SwParams::flags`.
    pub(super) flags: u32,
}

/// The slots a chunk of `tuples` tuples gets under a pool budget of `pool_bytes` on a device whose
/// largest storage binding holds `binding_bytes`: the widest record (`EwRayChan`) of every slot
/// must fit one binding, and one dispatch must address every slot.
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn pool_slots_for(tuples: usize, pool_bytes: u64, binding_bytes: u64) -> usize {
    let slots = (tuples as u64)
        .min(pool_bytes / SLOT_BYTES as u64)
        .min(binding_bytes / size_of::<EwRayChan>() as u64)
        .min(MAX_POOL_SLOTS as u64);
    usize::try_from(slots).expect("the dispatch slot limit fits the host word size")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn sorted_pool_requests_match_the_wide_oracle_with_32_and_64_bit_host_caps() {
    for mib in [16u64, 256, 4095, 4096] {
        let request = mib.to_string();
        let budget = sorted_requested(Some(&request)).expect("valid pool request");
        assert_eq!(u128::from(budget), u128::from(mib) * 1_048_576);

        for host_word_bits in [32, 64] {
            let word_max = (1u128 << host_word_bits) - 1;
            let tuples = 10_000_000;
            for binding in [287u64, 288, 128 * 1_048_576, 2 * 1024 * 1_048_576] {
                let out = pool_slots_for(tuples, budget, binding);
                let expected = 10_000_000u128
                    .min(u128::from(mib) * 1_048_576 / 712)
                    .min(u128::from(binding) / 288)
                    .min(65_535 * 64);
                assert_eq!(out as u128, expected);
                // The narrowing a host of that word size performs, on every host: the 32-bit
                // case fails here on a 64-bit host if the slot count outgrows `u32`.
                if host_word_bits == 32 {
                    assert!(u32::try_from(out).is_ok(), "32-bit slot count {out}");
                } else {
                    assert!(u64::try_from(out).is_ok(), "64-bit slot count {out}");
                }
                assert!(expected <= word_max, "{host_word_bits}-bit slot count");
                assert!(
                    expected * 288 <= word_max,
                    "{host_word_bits}-bit binding bytes"
                );
                assert_eq!(out == 0, binding < 288);
            }
        }
    }

    assert_eq!(sorted_requested(Some("18446744073709551616")), None);
    assert_eq!(sorted_requested(Some("4,096")), None);
    assert_eq!(sorted_requested(Some("0")), None);
    assert_eq!(sorted_requested(None), None);
}

/// The slots a chunk gets: the `planned` count, capped by the settings' own slot limit where the
/// settings have one (the unit tests and the `gpu-self-test` feature).
#[cfg(all(any(test, feature = "gpu-self-test"), not(target_arch = "wasm32")))]
pub(super) fn slots_under_settings(settings: SortedSettings, planned: usize) -> usize {
    settings
        .pool_slots
        .map_or(planned, |slots| slots.min(planned))
}

/// The slots a chunk gets: the `planned` count, as the settings carry no slot limit here.
#[cfg(all(not(any(test, feature = "gpu-self-test")), not(target_arch = "wasm32")))]
pub(super) const fn slots_under_settings(_settings: SortedSettings, planned: usize) -> usize {
    planned
}

/// The rounds a chunk of `tuples` tuples runs with `slots` slots before the drain. A pool as large
/// as the chunk is never refilled: one round per bounce plus the first front ends every path of
/// up to 32 bounces in the rounds. A smaller pool is refilled while tuples are left
/// ([`ROUNDS_PER_TUPLE`] rounds per tuple and slot), then gets the same tail. At most
/// [`MAX_ROUNDS`].
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn rounds_for(tuples: usize, slots: usize, max_bounces: u32) -> u32 {
    if tuples == 0 || slots == 0 {
        return 0;
    }
    let tail = max_bounces.min(TAIL_ROUNDS_MAX) + 1;
    let refill = if slots >= tuples {
        0
    } else {
        u32::try_from((tuples * ROUNDS_PER_TUPLE).div_ceil(slots)).unwrap_or(MAX_ROUNDS)
    };
    refill.saturating_add(tail).min(MAX_ROUNDS)
}
