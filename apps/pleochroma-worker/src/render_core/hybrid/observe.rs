//! Test observations of which engine traced which samples of one request.
//!
//! A [`RequestProbe`] belongs to one request. The tracer notes a share on it only after the
//! reporter has folded that share into the request's sum, so a cancelled or discarded attempt
//! leaves no trace.

use std::sync::Mutex;

/// The engine that traced a share of samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Gpu,
    Cpu,
}

/// The absolute samples `[first, first + count)` one engine traced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineRange {
    pub engine: Engine,
    pub first: u32,
    pub count: u32,
}

impl EngineRange {
    pub const fn new(engine: Engine, first: u32, count: u32) -> Self {
        Self {
            engine,
            first,
            count,
        }
    }

    /// The shares of the `consumed` samples a calibration probe left from `first` on: the GPU
    /// traces the probe's first two samples and the CPU its third.
    pub fn of_probe(first: u32, consumed: u32) -> Vec<Self> {
        let mut ranges = vec![Self::new(Engine::Gpu, first, consumed.min(2))];
        if consumed > 2 {
            ranges.push(Self::new(Engine::Cpu, first + 2, consumed - 2));
        }
        ranges
    }
}

/// The controls and observations of one request, owned by the test that makes it.
#[derive(Default)]
pub struct RequestProbe {
    /// Traces the GPU's shares on the CPU twin, so a split runs on a machine without an adapter.
    pub host_double: bool,
    folded: Mutex<Vec<EngineRange>>,
}

impl RequestProbe {
    pub fn with_host_double() -> Self {
        Self {
            host_double: true,
            folded: Mutex::default(),
        }
    }

    /// Records shares the reporter has folded.
    pub fn note(&self, ranges: &[EngineRange]) {
        crate::blocks::lock::lock(&self.folded).extend_from_slice(ranges);
    }

    /// Every folded share so far, in fold order.
    pub fn folded(&self) -> Vec<EngineRange> {
        crate::blocks::lock::lock(&self.folded).clone()
    }
}
