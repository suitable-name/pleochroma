//! The one `info!` line per request a coordinator serves.

use super::{
    LaneKey,
    plan::{Ask, Route},
};
use crate::{
    control::renders::{RenderRoute, RouteSink},
    stream_emit::StreamOutcome,
};
use pleochroma_net::messages::RenderRequest;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    sync::Mutex,
    time::Duration,
};

/// The lanes a job ran on, for its log line and the status's route text: one entry for
/// every lane the pool started, those it began with and those that joined it.
#[derive(Debug, Default)]
pub(super) struct LanesRun {
    lanes: Mutex<Vec<LaneKey>>,
    /// Where the route text of the request's render is kept up to date as lanes start.
    route: Option<RouteSink>,
}

impl LanesRun {
    /// A record that also tells `sink` who traces the render whenever a lane starts: what
    /// ran, not what the plan hoped for.
    pub(super) fn reporting(sink: RouteSink) -> Self {
        Self {
            lanes: Mutex::default(),
            route: Some(sink),
        }
    }

    /// The job runs on a lane of `key`'s machine.
    pub(super) fn add(&self, key: LaneKey) {
        let mut lanes = crate::blocks::lock::lock(&self.lanes);
        lanes.push(key);
        let route = self.route.as_ref().map(|_| route_of(&lanes));
        drop(lanes);
        if let (Some(sink), Some(route)) = (&self.route, route) {
            sink.set(&route);
        }
    }

    fn keys(&self) -> Vec<LaneKey> {
        crate::blocks::lock::lock(&self.lanes).clone()
    }

    /// How many lanes the job ran on (`0` while it has none).
    pub(super) fn count(&self) -> u32 {
        u32::try_from(self.keys().len()).unwrap_or(u32::MAX)
    }

    /// The machines as the log line names them: `own`, a worker's short certificate
    /// fingerprint or `#` and its id, each with ` xN` for N lanes on it, joined by ` + `
    /// (`none` before any).
    pub(super) fn text(&self) -> String {
        let mut counts: BTreeMap<LaneKey, u32> = BTreeMap::new();
        for key in self.keys() {
            *counts.entry(key).or_default() += 1;
        }
        machines_text(&counts)
    }
}

/// Who traces a request that ran on `lanes`: this computer when any lane is the own one,
/// and the number of distinct joined computers (all `--slots` connections of one computer
/// are one), not the number of connections or of computers that merely could have run it.
pub(super) fn route_of(lanes: &[LaneKey]) -> RenderRoute {
    let own = lanes.iter().any(|key| matches!(key, LaneKey::Own));
    let workers: BTreeSet<&LaneKey> = lanes
        .iter()
        .filter(|key| !matches!(key, LaneKey::Own))
        .collect();
    RenderRoute::new(own, workers.len())
}

/// The machines as a log line names them: `own`, a worker's short certificate fingerprint or
/// `#` and its id (see [`LaneKey`]'s `Display`), each with ` xN` for N > 1, joined by ` + `
/// (`none` when `counts` is empty).
pub(in crate::coordinator) fn machines_text(counts: &BTreeMap<LaneKey, u32>) -> String {
    if counts.is_empty() {
        return "none".to_string();
    }
    let mut text = String::new();
    for (key, count) in counts {
        if !text.is_empty() {
            text.push_str(" + ");
        }
        let _ = write!(text, "{key}");
        if *count > 1 {
            let _ = write!(text, " x{count}");
        }
    }
    text
}

/// How a request was executed, for its log line.
#[derive(Debug, Clone)]
pub(super) struct Served {
    /// The route: the own lane served it like a plain worker (`true`), or a job over the
    /// lane pool.
    pub direct: bool,
    /// The job was a whole-image one (one picture on one lane).
    pub whole_image: bool,
    /// How many lanes the request ran on: `1` for a direct request, else every lane its
    /// job ran on, late lanes and a reclaim's lanes included (`0` when it never got any).
    pub lanes: u32,
    /// The machines those lanes were on (see [`LanesRun`]): `own` for a direct request.
    pub on: String,
}

impl Served {
    /// How a request planned as `route` ran, given the lanes its job ran on (`run`, unused
    /// for a direct request).
    pub(super) fn new(route: Route, run: &LanesRun) -> Self {
        match route {
            Route::Direct => Self {
                direct: true,
                whole_image: false,
                lanes: 1,
                on: "own".to_string(),
            },
            Route::Job(plan) => Self {
                direct: false,
                whole_image: plan.whole_image,
                lanes: run.count(),
                on: run.text(),
            },
        }
    }
}

/// Logs how a request ended. A successful request otherwise leaves no console trace, so a
/// quiet console cannot tell "no longer asked" from "no longer answering".
///
/// `served` is how it ran; `elapsed` runs from planning to the end of the stream, viewer
/// wait (FIFO turn or whole-image slot) included.
pub(super) fn log(
    request: &RenderRequest,
    ask: Ask,
    served: &Served,
    elapsed: Duration,
    outcome: &StreamOutcome,
) {
    tracing::info!(
        request_id = request.request_id,
        intent = ?ask.intent,
        size = %format_args!("{}x{}", request.scene.width, request.scene.height),
        samples = request.samples,
        route = if served.direct { "direct" } else { "job" },
        whole_image = served.whole_image,
        lanes = served.lanes,
        on = ?served.on,
        ?elapsed,
        %outcome,
        "coordinator: served a render request"
    );
}
