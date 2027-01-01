//! Seeding the colored plan again replaces it: one plan of the name is left, with its color.

use crate::support::{Ctx, fixtures::seed_library, library_designs};
use pleochroma_cut::harness_support;

pub(super) fn seeding_twice_leaves_one_plan(ctx: &mut Ctx<'_>) {
    let seeded = ctx.relaunch_seeded("the colored plan seeded twice", |profile| {
        seed_library(profile, &library_designs())?;
        harness_support::seed_rough_color_plan(&[])?;
        harness_support::seed_rough_color_plan(&[]).map(drop)
    });
    if !seeded {
        return;
    }
    let plans = colored_plans();
    ctx.expect(
        matches!(
            plans.as_deref(),
            Ok([(name, 1)]) if name == "Amethyst Rough"
        ),
        "one-colored-plan",
        format!("one plan \"Amethyst Rough\" with a color was expected: {plans:?}"),
    );
}

/// The stored plans as their name and the number of colors stored for each.
fn colored_plans() -> Result<Vec<(String, i64)>, rusqlite::Error> {
    let library = rusqlite::Connection::open(harness_support::database_path())?;
    let mut statement = library.prepare(
        "SELECT name, (SELECT COUNT(*) FROM rough_colour AS color
                       WHERE color.plan_id = plan.plan_id)
         FROM saved_rough_plans AS plan ORDER BY plan_id",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}
