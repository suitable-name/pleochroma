//! A route of `harness_routes`, run with the harness' hands for the step the guide shows.

use super::{press::Hands, snap};
use crate::support::{Ctx, effects::Credit};
use pleochroma_cut::{
    harness_lessons::reading::ReadingRoute,
    harness_routes::{
        reading::reading_route,
        table::{Key, Route, Step},
    },
    harness_support,
};

/// What a route did: whether it ran to its end, the presses it made and, only then, the
/// callbacks for the effects it saw.
pub(super) struct RouteRun {
    pub(super) worked: bool,
    pub(super) presses: Vec<Credit>,
    pub(super) callbacks: Vec<&'static str>,
}

/// Runs the route of a reading step and judges its presses by whether it ran to its end. A
/// failing route records a finding. Returns the callbacks recorded as covered.
pub(super) fn run_reading(ctx: &mut Ctx<'_>, route: ReadingRoute, label: &str) -> Vec<String> {
    let at = snap(ctx.app.ui());
    let step = Step {
        lesson: &at.id,
        title: &at.title,
    };
    let mut hands = Hands::new(ctx, &at.id);
    let answer = reading_route(route)(&mut hands, step);
    let (presses, callbacks) = hands.take();
    for credit in presses {
        credit.judge(answer.is_ok());
    }
    if let Err(why) = answer {
        harness_support::clear_picker_answers();
        ctx.report.add_simple(
            "MainWindow",
            "tutorial-reading-route",
            format!("{label}: the reading step failed: {why}"),
        );
        return Vec::new();
    }
    callbacks
        .into_iter()
        .map(|name| {
            Credit::callback(name).verified();
            name.to_owned()
        })
        .collect()
}

/// Runs the route. A failing route records a finding and hands over its presses alone.
pub(super) fn run_route(ctx: &mut Ctx<'_>, route: &Route, label: &str) -> RouteRun {
    let at = snap(ctx.app.ui());
    let step = Step {
        lesson: &at.id,
        title: &at.title,
    };
    let mut hands = Hands::new(ctx, &at.id);
    let answer = (route.run)(&mut hands, step);
    let (presses, callbacks) = hands.take();
    let Err(why) = answer else {
        return RouteRun {
            worked: true,
            presses,
            callbacks,
        };
    };
    harness_support::clear_picker_answers();
    let check = match route.key {
        Key::Event(_) => "tutorial-event-route",
        Key::Goal(_) => "tutorial-goal-route",
    };
    ctx.report.add_simple(
        "MainWindow",
        check,
        format!("{label}: the route for {} failed: {why}", route.key),
    );
    RouteRun {
        worked: false,
        presses,
        callbacks: Vec::new(),
    }
}
