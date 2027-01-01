//! [`CompatColorMemo`]: the legacy color triple of a color variant, kept by its owner.
//!
//! A design file records next to a color variant the nearest legacy triple, for an older
//! build. Solving it is a search, and a document is saved again and again, so whoever owns the
//! document keeps one memo and passes it to each save. The memo holds the last inputs that
//! reach the solve (the tensor, its unit, the swatch width and the built-in host) with their
//! triple; a change to any of them solves again. There is no process-wide cache.

use super::variant_io::{built_in_host, legacy_triple_for_variant, swatch_width};
use crate::material::VariantChoice;
use pleochroma::optics::{absorption::AbsorptionTensor, materials::AbsorptionUnit};
use std::sync::{Arc, Mutex, PoisonError};

/// Everything the legacy triple is solved from.
#[derive(Debug, PartialEq)]
struct Inputs {
    absorption: AbsorptionTensor,
    unit: AbsorptionUnit,
    width_bits: u32,
    /// The built-in host's own name; `None` for a host that has no principal frame.
    host: Option<&'static str>,
}

/// The last solve: what went in and the triple that came out.
#[derive(Debug)]
struct Held {
    inputs: Inputs,
    triple: [f32; 3],
}

/// The legacy color triple of one document, solved once per set of inputs.
///
/// Clones share what they hold, so the snapshot a save worker takes of a document and the
/// document itself solve once between them. It is no part of a design: it changes no byte a
/// save writes, only whether the save has to solve.
#[derive(Debug, Clone, Default)]
pub struct CompatColorMemo {
    held: Arc<Mutex<Option<Held>>>,
    /// A work counter for tests; a normal build of an app has no such field.
    #[cfg(any(test, feature = "test-fixtures"))]
    solves: Arc<std::sync::atomic::AtomicU32>,
}

impl CompatColorMemo {
    /// The triple for `choice` on the host named `host_name`: the held one while the inputs
    /// are the same, else a fresh solve that is then held.
    pub(super) fn triple(&self, choice: &VariantChoice, host_name: Option<&str>) -> [f32; 3] {
        let inputs = Inputs {
            absorption: choice.absorption.clone(),
            unit: choice.unit,
            width_bits: swatch_width(choice).to_bits(),
            host: built_in_host(host_name).map(|host| host.name.as_str()),
        };
        // A panic while the lock was held leaves the old entry or none, both usable.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = held.as_ref()
            && last.inputs == inputs
        {
            return last.triple;
        }
        let triple = legacy_triple_for_variant(choice, inputs.host);
        #[cfg(any(test, feature = "test-fixtures"))]
        self.solves
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *held = Some(Held { inputs, triple });
        drop(held);
        triple
    }

    /// How many times this memo (with its clones) solved.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn solves(&self) -> u32 {
        self.solves.load(std::sync::atomic::Ordering::Relaxed)
    }
}
