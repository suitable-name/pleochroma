//! Which estimator the spectral path tracer runs at a partial Fresnel event.
//!
//! [`Estimator::Branching`] draws one outgoing direction using the hero wavelength.
//! [`Estimator::ExitCollection`] deposits the air leaf directly on a convex stone,
//! then follows the continuation inside the gem. A crystal can have two distinct
//! continuation directions, so collection samples those using the conditional proposal.
//!
//! The switch is a per-material setting,
//! [`crate::optics::raytracer::transport::PreparedMaterial::with_estimator`], plus a process
//! default, [`set_default_estimator`], that `PreparedMaterial::try_new` reads once per frame.
//! Off means identical: with [`Estimator::Branching`] every trace is bit-identical to a build
//! without the switch.
//!
//! The library's process default stays [`Estimator::Branching`], so every golden, pin, twin and
//! harness keeps its values. The applications render with exit collection
//! ([`Estimator::APP_DEFAULT`], set with [`set_default_estimator`] at start-up). The command line
//! has no estimator flag: it uses exit collection, except for a run with a path cache
//! flag, which uses branching. Branching is also the per-frame fallback where collection does
//! not apply.
//!
//! The frame tracer and the scalar entry point with a prepared material honour the switch.
//! Exit collection needs the following conditions. A trace that lacks any of them runs
//! [`Estimator::Branching`]:
//!
//! - next-event estimation is off (a studio rig or the daylight dome; an HDR map and the
//!   Daylight + Sun rig turn it on);
//! - the material does not fluoresce;
//! - the resolved surface is ideal (no legacy frosting, ground or rough facet, or abraded edge);
//! - there is no Tray Reflection (a collected leaf cannot follow a floor bounce);
//! - the stone is convex (no tools), on every engine: a stone with tools renders with
//!   [`Estimator::Branching`] on the CPU and on the GPU alike, so a hybrid frame never mixes the
//!   two estimators.
//!
//! The CPU tracer, the GPU megakernel (the staged kernel and the single kernel, each with its
//! live, table and tray-shadow variants), the event wavefront and
//! the sorted wavefront implement it; `GpuTransportParams::with_estimator` in `renderer::buffers`
//! holds the GPU's side of the rule. The bounce wavefront, the path cache and the
//! reference tracer always run [`Estimator::Branching`].

use std::sync::atomic::{AtomicBool, Ordering};

/// Which estimator a prepared trace uses at a partial Fresnel event.
///
/// The variant order is part of the wire format (postcard writes the variant index as a
/// varint): never reorder or insert before the last variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Estimator {
    /// Samples one outgoing channel using the hero wavelength. The library default.
    #[default]
    Branching,
    /// Collects the air leaf and samples the continuation when distinct crystal modes
    /// propagate. The module documentation describes when branching applies instead.
    ExitCollection,
}

impl Estimator {
    /// The estimator the applications start with. The library's own process default
    /// ([`default_estimator`]) stays [`Self::Branching`]; an application passes this to
    /// [`set_default_estimator`] at start-up.
    pub const APP_DEFAULT: Self = Self::ExitCollection;

    /// The word a job token and the messages use for this estimator: `"branching"` or
    /// `"collect"`.
    #[must_use]
    pub const fn cli_word(self) -> &'static str {
        match self {
            Self::Branching => "branching",
            Self::ExitCollection => "collect",
        }
    }
}

/// The process default [`PreparedMaterial::try_new`] reads; `false` is [`Estimator::Branching`].
///
/// [`PreparedMaterial::try_new`]: crate::optics::raytracer::transport::PreparedMaterial::try_new
static DEFAULT_COLLECTION: AtomicBool = AtomicBool::new(false);

/// Sets the process default estimator.
///
/// Call it once at start-up, before any frame is prepared: a [`PreparedMaterial`] reads the
/// default when it is built, so a change affects only frames prepared afterwards. The
/// applications apply [`Estimator::APP_DEFAULT`] here at start-up; the command line applies its
/// estimator per run (exit collection, or branching for a path cache run).
///
/// [`PreparedMaterial`]: crate::optics::raytracer::transport::PreparedMaterial
pub fn set_default_estimator(mode: Estimator) {
    DEFAULT_COLLECTION.store(mode == Estimator::ExitCollection, Ordering::Relaxed);
}

/// The process default set by [`set_default_estimator`] ([`Estimator::Branching`] initially).
#[must_use]
pub fn default_estimator() -> Estimator {
    if DEFAULT_COLLECTION.load(Ordering::Relaxed) {
        Estimator::ExitCollection
    } else {
        Estimator::Branching
    }
}
