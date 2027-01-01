//! The checks of the Material Reference window's table: sort, filter chips, search and the B-G /
//! F-C switch.

use super::{FILTERS, filter_count, in_reference, row_count, sweep_window, window_view};
use crate::support::{Ctx, app::pump, effects::Credit, query::is_clickable_role};
use pleochroma_cut::{
    MaterialReferenceModel, MaterialReferenceWindow,
    harness_effects::judges::reference::{
        HARDNESS_COLUMN, HardnessRow, hardness_lower_end, hardness_sort_problem, scale_problem,
    },
    harness_routes::control::Control,
};
use pleochroma_editor::material_reference::{
    Filter,
    text::{SEARCH_PLACEHOLDER, filter_hint, filter_label},
};
use slint::{ComponentHandle, Model};

/// Why the table is not sorted by hardness in the direction `descending`.
fn sort_problem(model: &MaterialReferenceModel<'_>, descending: bool) -> Option<String> {
    let rows: Vec<_> = model.get_rows().iter().collect();
    let hardness: Vec<HardnessRow<'_>> = rows
        .iter()
        .map(|row| HardnessRow {
            name: &row.name,
            lo: hardness_lower_end(&row.hardness, row.hardness_hi),
            hi: row.hardness_hi,
        })
        .collect();
    hardness_sort_problem(
        model.get_sort_column(),
        model.get_sort_descending(),
        &hardness,
        descending,
    )
}

/// Sorts by Hardness through its header, twice: the column is Hardness and the rows are in order,
/// ascending, then descending.
pub fn check_sort(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    ctx.expect(
        model.get_sort_column() == 0 && !model.get_sort_descending(),
        "mr-default-sort",
        format!(
            "the default sort is column {} ({}), expected Name ascending",
            model.get_sort_column(),
            if model.get_sort_descending() {
                "descending"
            } else {
                "ascending"
            }
        ),
    );
    let header = in_reference(Control::starting("Sort by Hardness"));
    // A new column starts ascending; the second press reverses.
    for descending in [false, true] {
        let credit = ctx.press_or_drive(header, |_| model.invoke_sort_clicked(HARDNESS_COLUMN));
        pump(250);
        let problem = sort_problem(&model, descending);
        if let Some(credit) = credit {
            credit
                .drives("MaterialReferenceModel.sort_clicked")
                .judge(problem.is_none());
        }
        if let Some(why) = problem {
            ctx.expect(false, "mr-sort-order", why);
        }
    }
    ctx.check_health("Material Reference sorted by Hardness");
    sweep_window(ctx, window, "Material Reference, sorted by Hardness");
}

/// Presses every filter chip and checks the row count against the chip's count.
pub fn check_filters(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    ctx.expect(
        model.get_filter_counts().row_count() == 5,
        "mr-filter-counts",
        format!(
            "the window holds {} filter counts, expected 5",
            model.get_filter_counts().row_count()
        ),
    );
    check_filter_hints(ctx, window);
    for (label, index) in FILTERS {
        // The chip's text ends with its count, so it is found by its start.
        let chip = in_reference(Control::starting(label).inside_component("FilterChips"));
        let credit = ctx.press_or_drive(chip, |_| model.invoke_filter_chosen(index));
        pump(200);
        ctx.expect(
            model.get_filter() == index,
            "mr-filter-chip",
            format!("the {label:?} chip did not select filter {index}"),
        );
        let expected = filter_count(&model, index);
        // "My Materials" holds nothing in this profile.
        let counted =
            expected == Some(row_count(&model)) && (index != 4 || row_count(&model) == 0);
        if let Some(credit) = credit {
            credit
                .drives("MaterialReferenceModel.filter_chosen")
                .judge(counted);
        }
        ctx.expect(
            expected == Some(row_count(&model)),
            "mr-filter-rows",
            format!(
                "filter {label:?}: the table holds {} row(s), its chip counts {expected:?}",
                row_count(&model)
            ),
        );
        if index == 0 {
            ctx.expect(
                row_count(&model) >= 40,
                "mr-all-rows",
                format!(
                    "the All filter lists {} row(s), expected the 40 built-ins at least",
                    row_count(&model)
                ),
            );
        }
        if index == 3 {
            sweep_window(ctx, window, "Material Reference, Glass filter");
        }
    }
    ctx.check_health("Material Reference filter chips");
}

/// Every filter chip says what it shows.
fn check_filter_hints(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let view = window_view(window);
    for filter in [
        Filter::All,
        Filter::Natural,
        Filter::Synthetic,
        Filter::Glass,
        Filter::Custom,
    ] {
        let start = format!("{}  ", filter_label(filter));
        let said = view
            .elements()
            .into_iter()
            .find(|element| {
                element.accessible_role().is_some_and(is_clickable_role)
                    && element
                        .accessible_label()
                        .is_some_and(|label| label.starts_with(&start))
            })
            .and_then(|element| element.accessible_description());
        ctx.expect(
            said.as_deref() == Some(filter_hint(filter)),
            "mr-filter-hint",
            format!(
                "the {:?} chip says {said:?}, expected {:?}",
                filter_label(filter),
                filter_hint(filter)
            ),
        );
    }
}

/// The search field narrows the table and clearing it restores it.
pub fn check_search(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    let all = row_count(&model);
    ctx.expect(
        window_view(window).has(SEARCH_PLACEHOLDER),
        "mr-search-field",
        format!("the window has no search field with the placeholder {SEARCH_PLACEHOLDER:?}"),
    );
    // The field's own edit handler runs on typing; the model write and the callback are what it
    // does.
    let credit = Credit::callback("MaterialReferenceModel.query_edited");
    model.set_query("garnet".into());
    model.invoke_query_edited("garnet".into());
    pump(250);
    let found = row_count(&model);
    credit.judge(found > 0 && found < all);
    ctx.expect(
        found > 0 && found < all,
        "mr-search-narrows",
        format!("the query \"garnet\" leaves {found} of {all} row(s)"),
    );
    model.set_query("zzzzqq".into());
    model.invoke_query_edited("zzzzqq".into());
    pump(250);
    ctx.expect(
        row_count(&model) == 0,
        "mr-search-none",
        format!(
            "a query nothing matches leaves {} row(s)",
            row_count(&model)
        ),
    );
    ctx.check_health("Material Reference search without a match");
    sweep_window(ctx, window, "Material Reference, search without a match");
    model.set_query("".into());
    model.invoke_query_edited("".into());
    pump(250);
    ctx.expect(
        row_count(&model) == all,
        "mr-search-clears",
        format!(
            "clearing the query leaves {} of {all} row(s)",
            row_count(&model)
        ),
    );
}

/// The dispersion figure of each row, as the table prints it.
fn dispersions(model: &MaterialReferenceModel<'_>) -> Vec<String> {
    model
        .get_rows()
        .iter()
        .map(|row| row.dispersion.to_string())
        .collect()
}

/// The B-G / F-C switch: the figures change and come back.
pub fn check_scale(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    let b_g = "B\u{2013}G";
    let f_c = "F\u{2013}C";
    ctx.expect(
        model.get_dispersion_bg(),
        "mr-scale-default",
        "the window does not open on the B-G dispersion figure",
    );
    let before = dispersions(&model);
    let mut changed = false;
    for (label, bg) in [(f_c, false), (b_g, true)] {
        let segment = in_reference(Control::named(label));
        let credit = ctx.press_or_drive(segment, |_| model.invoke_scale_chosen(bg));
        pump(200);
        ctx.expect(
            model.get_dispersion_bg() == bg,
            "mr-scale-switch",
            format!("the {label:?} segment did not set dispersion_bg to {bg}"),
        );
        let problem = scale_problem(&before, &dispersions(&model), !bg);
        changed |= !bg && problem.is_none();
        if let Some(credit) = credit {
            credit
                .drives("MaterialReferenceModel.scale_chosen")
                .judge(changed && problem.is_none());
        }
        if let Some(why) = problem {
            ctx.expect(false, "mr-scale-switch", why);
        }
    }
    ctx.check_health("Material Reference dispersion switch");
}
