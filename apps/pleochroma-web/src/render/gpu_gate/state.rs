//! The gate's state: what the running step is, what the adapter's records hold and what this
//! page session has compiled or seen fail.

use crate::storage::admission::AdmissionRecord;
use pleochroma_web_core::gpu_admission::ISOTROPIC_CLASS;
use slint::Timer;
use std::collections::{BTreeMap, BTreeSet};

/// The step of a run that is going.
#[derive(Default)]
pub(super) struct RunStep {
    /// "Test GPU" is running (compile, then the self-check).
    pub(super) testing: bool,
    /// The `admit` compile after a reload is running.
    pub(super) admitting: bool,
    /// The GPU worker was spawned and has not reported its adapter yet.
    pub(super) starting: bool,
}

/// How the running run behaves and ends.
#[derive(Default)]
pub(super) struct RunFlags {
    /// The run may start the test by itself (page load, setting switched on).
    pub(super) auto: bool,
    /// The end of the run says what the app renders with (a message).
    pub(super) announce_pending: bool,
    /// The running compile ends with the 16x16 test render.
    pub(super) with_self_check: bool,
}

/// What this browser or device cannot do.
#[derive(Default)]
pub(super) struct Limits {
    /// The reduced device can run Ray-Traced but not the eight-buffer event kernels.
    pub(super) ray_only_device: bool,
    /// The browser has no WebGPU.
    pub(super) no_webgpu: bool,
    /// The run was blocked before the adapter was known (the start-up marker of the last
    /// run was still there); "Forget GPU Test Result" then starts it again.
    pub(super) blocked_at_start: bool,
}

/// The failures of this page session.
#[derive(Default)]
pub(super) struct Failures {
    /// A compile failed in this page's worker, which refuses every later compile.
    pub(super) compile_blocked: bool,
    /// A run of this session failed.
    pub(super) failed_in_session: bool,
}

#[derive(Default)]
pub(super) struct GateState {
    pub(super) limits: Limits,
    /// The admission key of this adapter per compile unit (`classes::tracked_units`: a class's
    /// base set or one kernel feature of it), once the adapter is known.
    pub(super) keys: BTreeMap<u32, String>,
    /// The record of each compile unit: what is stored, and the running compile's marker.
    pub(super) records: BTreeMap<u32, AdmissionRecord>,
    /// The compile unit the running (or the last) test or `admit` compile is for; the isotropic
    /// class before any ran.
    pub(super) run_class: Option<u32>,
    pub(super) step: RunStep,
    /// The compile units (class base sets and kernel features) whose whole kernel list this
    /// page's GPU worker compiled (by a test or by `admit`).
    pub(super) compiled_classes: BTreeSet<u32>,
    /// The compile units that failed on their own in this page session, with the reason. The
    /// worker refuses compiles after a failure, so only a reload tests them again.
    pub(super) class_failed: BTreeMap<u32, String>,
    pub(super) failures: Failures,
    pub(super) compiled_kernels: BTreeSet<String>,
    /// The page-side deadline of the running step.
    pub(super) deadline: Timer,
    pub(super) flags: RunFlags,
    /// The readable name of the adapter, once known.
    pub(super) adapter_name: Option<String>,
}

impl GateState {
    /// The compile unit of the running (or the last) compile.
    pub(super) const fn run(&self) -> u32 {
        match self.run_class {
            Some(class) => class,
            None => ISOTROPIC_CLASS,
        }
    }

    /// The admission key of [`Self::run`]'s class, when the adapter is known.
    pub(super) fn run_key(&self) -> Option<String> {
        self.keys.get(&self.run()).cloned()
    }

    /// The record of [`Self::run`]'s class.
    pub(super) fn run_record(&self) -> Option<AdmissionRecord> {
        self.records.get(&self.run()).cloned()
    }

    /// A run (start, test or `admit` compile) is going.
    pub(super) const fn busy(&self) -> bool {
        self.step.testing || self.step.admitting || self.step.starting
    }

    /// This page's worker compiled the kernels of compile unit `class` (a class's base set or a
    /// kernel feature).
    pub(super) fn compiled(&self, class: u32) -> bool {
        self.compiled_classes.contains(&class)
    }
}
