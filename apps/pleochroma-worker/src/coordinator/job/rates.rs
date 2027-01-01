//! Lane identities and the coordinator-wide book of measured lane rates.
//!
//! [`RateBook`] is kept in `Coordinator::rates` and keyed by [`LaneKey`].

use crate::coordinator::WorkerInfo;
use pleochroma_net::{
    admin::status::fingerprint_short,
    tls::{Fingerprint, fingerprint_to_hex},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Which lane a rate belongs to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LaneKey {
    /// The own lane.
    Own,
    /// A joined worker, by [`WorkerIdentity`].
    Worker(WorkerIdentity),
}

impl LaneKey {
    /// The lane key for a joined worker.
    ///
    /// Its certificate fingerprint when it has one (the identity that survives reconnects, see
    /// [`WorkerInfo::fingerprint`]; the label is a name two computers can share), else its
    /// ephemeral per-registration id, which lets one connection's rate converge but starts over
    /// on reconnect.
    #[must_use]
    pub fn for_worker(info: &WorkerInfo) -> Self {
        Self::Worker(info.fingerprint.map_or(
            WorkerIdentity::Id(info.worker_id),
            WorkerIdentity::Fingerprint,
        ))
    }

    /// Whether `info` is a connection of the joined worker this key names.
    #[must_use]
    pub fn is_worker(&self, info: &WorkerInfo) -> bool {
        match self {
            Self::Own => false,
            Self::Worker(WorkerIdentity::Fingerprint(fp)) => info.fingerprint.as_ref() == Some(fp),
            Self::Worker(WorkerIdentity::Id(id)) => {
                info.fingerprint.is_none() && info.worker_id == *id
            }
        }
    }
}

impl fmt::Display for LaneKey {
    /// `own`, a joined worker's short certificate fingerprint, or `#` and its id without one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Own => f.write_str("own"),
            Self::Worker(WorkerIdentity::Fingerprint(fp)) => {
                f.write_str(&fingerprint_short(&fingerprint_to_hex(fp)))
            }
            Self::Worker(WorkerIdentity::Id(id)) => write!(f, "#{id}"),
        }
    }
}

/// A joined worker's identity for [`LaneKey::Worker`]. See [`LaneKey::for_worker`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkerIdentity {
    /// The worker certificate's fingerprint: stable across `join --slots K` and reconnects,
    /// and different for two computers that carry the same label.
    Fingerprint(Fingerprint),
    /// The coordinator-assigned per-registration id: the fallback without a certificate.
    Id(u32),
}

/// Measured lane rates, shared coordinator-wide across every viewer connection.
///
/// Kept in `Coordinator::rates` so a live view's chunk sizing converges and a GUI
/// export's successive one-shot connections reuse calibration instead of re-probing.
///
/// A `BTreeMap`, not a hash map, purely to keep iteration/debug output deterministic;
/// lookups are by exact key equality either way.
///
/// Stored in PIXEL-samples per second (`rate * pixels`), not plain samples per second
/// -- a lane's throughput is roughly proportional to the image's pixel count (more
/// pixels, more rays per sample), so a rate measured on one request's resolution (a
/// live-view preview, say) read back as-is for a very differently sized later request
/// (a full batch export) would size that request's chunks from a wildly wrong figure.
/// Normalising by pixel count at the edges ([`Self::get`]/[`Self::set`]) keeps
/// the estimate comparable across resolutions.
#[derive(Debug, Default)]
pub struct RateBook {
    rates: BTreeMap<LaneKey, f64>,
}

impl RateBook {
    /// The measured rate of `key` for an image of `pixels` pixels, if any: the stored
    /// pixel-samples/sec figure divided back down to plain samples/sec at this size.
    #[must_use]
    pub fn get(&self, key: &LaneKey, pixels: u32) -> Option<f64> {
        self.rates
            .get(key)
            .map(|&pixel_rate| pixel_rate / f64::from(pixels.max(1)))
    }

    /// The measured rate of joined worker `info` for an image of `pixels` pixels, if
    /// any.
    #[must_use]
    pub fn worker(&self, info: &WorkerInfo, pixels: u32) -> Option<f64> {
        self.get(&LaneKey::for_worker(info), pixels)
    }

    /// Records `rate` samples/sec measured on an image of `pixels` pixels for `key`.
    pub fn set(&mut self, key: LaneKey, pixels: u32, rate: f64) {
        self.rates.insert(key, rate * f64::from(pixels.max(1)));
    }

    /// The measured rate of `key` in pixel-samples per second, if any.
    ///
    /// That is samples per second times the image's pixels: one figure for every image size.
    #[must_use]
    pub fn pixel_rate(&self, key: &LaneKey) -> Option<f64> {
        self.rates.get(key).copied()
    }

    /// Drops the rate of every worker keyed by its per-registration id that is not among
    /// `registered`: that worker left, and a reconnect gets a new id and so a new entry.
    /// A rate kept under a certificate fingerprint survives, so does the own lane's:
    /// the same computer coming back finds its rate.
    /// Returns how many entries went.
    pub fn forget_departed(&mut self, registered: &BTreeSet<LaneKey>) -> usize {
        let before = self.rates.len();
        self.rates.retain(|key, _| {
            !matches!(key, LaneKey::Worker(WorkerIdentity::Id(_))) || registered.contains(key)
        });
        before - self.rates.len()
    }

    /// How many keys the book holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rates.len()
    }

    /// Whether the book holds no rate.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rates.is_empty()
    }
}
