//! Library routes for retrying an import and waiting for the filtered list.

use super::{Hands, Mute, Muted, at_step, drive, run_with, tell_ledger};
use crate::support::{Ctx, app::{DEFAULT_SIZE, MINIMUM_SIZE, pump}, library_designs, said};
use pleochroma_cut::{
    LibraryModel,
    harness_effects::scroll_search::in_view,
    harness_routes::{
        control::Control,
        files::EXPORTED_ASC,
        library::put_filters_back,
        operator::Operator,
        table::{Key, Route, Step, route},
    },
    harness_support,
};
use pleochroma_editor::guide::viewing_events::{
    LIBRARY_IMPORTED, LIBRARY_RANGE_SET, LIBRARY_SHAPE_OR_GEAR_CHOSEN,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// Fails if the import route takes a refused file for a success or does not say why, or presses
/// Import again while the panel of the failed import is still open.
pub(super) fn a_refused_import_is_named_and_a_good_one_passes(ctx: &mut Ctx<'_>) {
    let step = Step { lesson: "library-import", title: "Import it" };
    if at_step(ctx, step.lesson, step.title).is_none() {
        return;
    }
    let Some(import) = route(Key::Event(LIBRARY_IMPORTED), step) else {
        ctx.expect(false, "tutorial-route-check", "the import step has no route");
        return;
    };
    let exported = Hands::new(ctx, step.lesson).output_file(EXPORTED_ASC);
    let prepared = exported.and_then(|path| {
        let good = std::fs::read(&path).map_err(|e| format!("read the export: {e}"))?;
        if good.is_empty() {
            return Err("File > Export Edited .asc wrote an empty file".to_owned());
        }
        std::fs::write(&path, "not a design\n").map_err(|e| format!("spoil the export: {e}"))?;
        Ok((path, good))
    });
    let (path, good) = match prepared {
        Ok(prepared) => prepared,
        Err(why) => {
            ctx.expect(false, "tutorial-route-check", why);
            return;
        }
    };
    let refused = check_import_refusal(ctx, import, step);
    if let Err(e) = std::fs::write(&path, good) {
        ctx.expect(false, "tutorial-route-check", format!("restore the export: {e}"));
        return;
    }
    if refused {
        check_import_retry(ctx, import, step);
    }
    tell_ledger(ctx);
}

const IMPORT_REFUSAL: &str = "No design was imported. 1 file was not imported (edited.asc (parse error: missing required 'g' (gear teeth) header line)).";

fn check_import_refusal(ctx: &mut Ctx<'_>, import: &Route, step: Step<'_>) -> bool {
    tell_ledger(ctx);
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "tutorial-route-check",
        "the invalid import starts with an empty picker queue",
    ) {
        return false;
    }
    let before = harness_support::tutorial_event_count(LIBRARY_IMPORTED);
    let expected = format!("Import: {IMPORT_REFUSAL}");
    let mark = harness_support::message_mark();
    let bad = drive::with_hands(ctx, step.lesson, |hands| {
        let reply = (import.run)(hands, step);
        let after = harness_support::tutorial_event_count(LIBRARY_IMPORTED);
        let import_open = hands.ui().global::<LibraryModel>().get_import_open();
        let pending = harness_support::pending_picker_answers();
        if reply.as_ref().is_err_and(|why| why == &expected) && after == before
            && import_open && pending == 0 && only_import_refusal(mark)
        {
            // The bad file did exactly what these presses were meant to prove.
            return Ok(());
        }
        Err(format!("invalid import gave {reply:?}; events {before} to {after}, panel open {import_open}, pending picker answers {pending}"))
    });
    let seen = only_import_refusal(mark) && ctx.expect_message(mark, "error", IMPORT_REFUSAL);
    ctx.expect(
        bad.is_ok() && seen,
        "tutorial-route-check",
        format!("import must say the exact parse refusal once, keep its panel, and consume the picker: {bad:?}, message matched and consumed {seen}"),
    )
}

fn only_import_refusal(mark: usize) -> bool {
    let mut problems = said::messages(mark).into_iter()
        .filter(|message| matches!(message.kind.as_str(), "error" | "warning"));
    matches!(problems.next(), Some(message) if message.window == "MainWindow"
        && message.kind == "error" && message.said.is(IMPORT_REFUSAL))
        && problems.next().is_none()
}

fn check_import_retry(ctx: &mut Ctx<'_>, import: &Route, step: Step<'_>) {
    let before = harness_support::tutorial_event_count(LIBRARY_IMPORTED);
    let again = drive::with_hands(ctx, step.lesson, |hands| {
        (import.run)(&mut Muted::new(hands, Some(Mute::Forbidden("Import"))), step)?;
        let after = harness_support::tutorial_event_count(LIBRARY_IMPORTED);
        let pending = harness_support::pending_picker_answers();
        if after == before + 1 && pending == 0 {
            Ok(())
        } else {
            Err(format!("retry import events {before} to {after}, pending picker answers {pending}"))
        }
    });
    ctx.expect(
        again.is_ok(),
        "tutorial-route-check",
        format!("a good file after the refused one gave {again:?}"),
    );
}

const SHAPE_STEP: Step<'static> = Step { lesson: "library-filters", title: "Pick a shape" };

/// Exercises the actual Shape Filter at both sizes and denies a previous matching or empty page.
pub(super) fn a_shape_selection_needs_its_own_list(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let Some(shape) = route(Key::Event(LIBRARY_SHAPE_OR_GEAR_CHOSEN), SHAPE_STEP) else {
        ctx.expect(false, "tutorial-route-check", "the Shape Filter step has no route");
        return;
    };
    for (width, height) in [MINIMUM_SIZE, DEFAULT_SIZE] {
        if !ctx.relaunch_with_library(&designs)
            || at_step(ctx, SHAPE_STEP.lesson, SHAPE_STEP.title).is_none()
        {
            return;
        }
        ctx.app.set_size(width, height);
        let result = drive::with_hands(ctx, SHAPE_STEP.lesson, |hands| {
            let ui = hands.ui();
            let library = ui.global::<LibraryModel>();
            let source = library.get_source_epoch();
            hands.wait_for("the unfiltered seed catalogue did not land", &mut || {
                let total = library.get_total_count();
                library.get_source_epoch() == source
                    && !library.get_searching()
                    && library.get_local_search_request() == harness_support::search_landed()
                    && library.get_diagram_list().row_count() == designs.len()
                    && usize::try_from(total).ok() == Some(designs.len())
                    && library.get_matched_count() == total
                    && library.get_selected_shape_index() == 0
            })?;
            let before = library.get_local_search_request();
            // The UI can update the row model in place, so preserve the original IDs and shapes.
            let seed_rows: Vec<_> = library.get_diagram_list().iter()
                .map(|row| (row.id, row.shape)).collect();
            (shape.run)(hands, SHAPE_STEP)?;
            let index = usize::try_from(library.get_selected_shape_index())
                .map_err(|why| format!("invalid selected shape: {why}"))?;
            let label = library.get_shape_options().row_data(index)
                .filter(|_| index > 0).ok_or("no shape is selected")?;
            let mut expected: Vec<_> = seed_rows.iter().filter(|(_, name)| *name == label)
                .map(|(id, _)| *id).collect();
            expected.sort_unstable();
            let asked = library.get_local_search_request();
            if expected.is_empty() || shown_ids(&library) != expected
                || usize::try_from(library.get_matched_count()).ok() != Some(expected.len())
                || library.get_source_epoch() != source || asked == before
                || library.get_searching() || harness_support::search_landed() != asked
            {
                return Err(format!("the new list of {label:?} did not match the seeded design IDs"));
            }
            check_held_shape(hands, shape, &library, &expected)?;
            search_for_no_shapes(hands, &library)?;
            check_held_shape(hands, shape, &library, &[])
        });
        if !ctx.expect(
            result.is_ok(),
            "tutorial-route-check",
            format!("Shape Filter at {width}x{height}: {result:?}"),
        ) {
            return;
        }
    }
}

fn shown_ids(library: &LibraryModel<'_>) -> Vec<i32> {
    let mut ids: Vec<_> = library.get_diagram_list().iter().map(|row| row.id).collect();
    ids.sort_unstable();
    ids
}

fn search_for_no_shapes(hands: &mut dyn Operator, library: &LibraryModel<'_>) -> Result<(), String> {
    const NO_MATCH: &str = "no such fixture for the shape route";
    let search = Control::named("Search the Library").role(AccessibleRole::TextInput);
    let before = library.get_local_search_request();
    hands.type_into(search, NO_MATCH)?;
    hands.wait_for("the deliberate empty search did not land", &mut || {
        let asked = library.get_local_search_request();
        asked != before && harness_support::search_landed() == asked
            && !library.get_searching() && library.get_matched_count() == 0
            && library.get_diagram_list().row_count() == 0 && library.get_search_text() == NO_MATCH
    })
}

fn check_held_shape(
    hands: &mut dyn Operator,
    shape: &Route,
    library: &LibraryModel<'_>,
    old_ids: &[i32],
) -> Result<(), String> {
    let before = library.get_local_search_request();
    let source = library.get_source_epoch();
    let old_matches = library.get_matched_count();
    let old_choice = library.get_selected_shape_index();
    let hold = harness_support::LIBRARY_SEARCHES.block();
    let (reply, missed) = {
        let mut muted = Muted::new(hands, Some(Mute::Forbidden("No Such Control")));
        ((shape.run)(&mut muted, SHAPE_STEP), muted.missed())
    };
    hands.wait_for("the new Shape Filter search did not reach the worker gate", &mut || {
        hold.waiting() == 1
    })?;
    let asked = library.get_local_search_request();
    if !reply.as_ref().is_err_and(|why| why.starts_with("Shape Filter: no fresh search landed"))
        || missed != 1 || asked == before || harness_support::search_landed() != before
        || library.get_source_epoch() != source || library.get_matched_count() != old_matches
        || shown_ids(library) != old_ids
        || (!old_ids.is_empty() && library.get_selected_shape_index() != old_choice)
    {
        return Err(format!(
            "a stale page with {} rows was taken for a new shape: request {before} to {asked}, {missed} missed waits, {reply:?}",
            old_ids.len()
        ));
    }
    drop(hold);
    hands.wait_for("the released Shape Filter search did not land", &mut || {
        !library.get_searching() && library.get_source_epoch() == source
            && library.get_local_search_request() == asked && harness_support::search_landed() == asked
            && library.get_matched_count() == old_matches && shown_ids(library) == old_ids
    })
}

/// Fails if the range route takes the list from before its drag for the answer.
pub(super) fn a_range_without_its_list_is_reported(ctx: &mut Ctx<'_>) {
    const FILTER_LESSON: &str = "library-filters";
    const TITLE: &str = "Range filters";
    let key = Key::Event(LIBRARY_RANGE_SET);
    // The lesson's filters need designs to narrow.
    if !ctx.relaunch_with_library(&library_designs())
        || at_step(ctx, FILTER_LESSON, TITLE).is_none()
    {
        return;
    }
    let searches = harness_support::LIBRARY_SEARCHES.block();
    // Mutes nothing the route presses; it only shortens the wait.
    let mute = Some(Mute::Forbidden("No Such Control"));
    let (late, _) = run_with(ctx, key, FILTER_LESSON, mute);
    drop(searches);
    ctx.expect(
        late.as_ref()
            .is_err_and(|why| why.as_str() == "the search of the range did not land"),
        "tutorial-route-check",
        format!("a search that does not land gave {late:?}"),
    );
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    if at_step(ctx, FILTER_LESSON, TITLE).is_none() {
        return;
    }
    let (shown, _) = run_with(ctx, key, FILTER_LESSON, None);
    let asked = ctx
        .app
        .ui()
        .global::<LibraryModel>()
        .get_local_search_request();
    let landed = harness_support::search_landed();
    ctx.expect(
        shown.is_ok() && landed == asked,
        "tutorial-route-check",
        format!("the range: {shown:?}, search {asked} asked, {landed} shown"),
    );
}

/// Fails when a short, already open panel is toggled shut or its scrolled Reset press cannot be
/// reached, and when a real Reset accepts the earlier search result as its own.
pub(super) fn a_scrolled_filter_reset_needs_its_own_page(ctx: &mut Ctx<'_>) {
    const LESSON: &str = "library-filters";
    const CHECK: &str = "tutorial-route-check";
    for blocked in [true, false] {
        if !ctx.relaunch_with_library(&library_designs()) {
            return;
        }
        let mut full: Vec<_> = ctx.app.ui().global::<LibraryModel>()
            .get_diagram_list().iter().map(|row| row.id).collect();
        full.sort_unstable();
        if at_step(ctx, LESSON, "Put everything back").is_none() {
            return;
        }
        ctx.app.set_size(1366, 560);
        pump(100);
        let reset = drive::with_hands(ctx, LESSON, |hands| {
            let ui = hands.ui();
            let library = ui.global::<LibraryModel>();
            let narrowed = library.get_matched_count();
            if narrowed <= 0 || narrowed >= library.get_total_count() || library.get_sort_order_index() != 2
                || !library.invoke_filters_active()
            {
                return Err("the lesson did not really narrow the catalogue and choose Newest".into());
            }
            require_filter_header(hands, "Filters (A Filter Is On)")?;
            open_and_scroll_filters(hands)?;
            if blocked {
                return check_stale_filter_page(hands, &library, narrowed);
            }
            let source = library.get_source_epoch();
            let before = library.get_local_search_request();
            put_filters_back(hands)?;
            let asked = library.get_local_search_request();
            let mut shown: Vec<_> = library.get_diagram_list().iter().map(|row| row.id).collect();
            shown.sort_unstable();
            if asked == before || asked != harness_support::search_landed()
                || library.get_searching() || hands.shows(SCROLLED_FILTERS) || shown != full
                || library.get_source_epoch() != source
                || !library.get_search_text().is_empty()
                || library.get_selected_shape_index() != 0 || library.get_selected_gear_index() != 0
                || library.get_matched_count() != library.get_total_count()
                || library.get_sort_order_index() != 2 || library.invoke_filters_active()
            {
                return Err(format!(
                    "Reset did not close the panel and restore the exact catalogue in Newest order: request {before} to {asked}, {} of {} matches",
                    library.get_matched_count(), library.get_total_count(),
                ));
            }
            require_filter_header(hands, "Filters")
        });
        if !ctx.expect(reset.is_ok(), CHECK, format!("the scrolled Reset with search blocked={blocked}: {reset:?}")) {
            return;
        }
    }
}

const SCROLLED_FILTERS: Control<'static> = Control::element("FilterPanel::panel_scroll");
const FILTER_CAPTION: &str = "Advanced Filters";

fn require_filter_header(hands: &mut dyn Operator, expected: &str) -> Result<(), String> {
    let buttons = hands.find(Control::starting("Filters").role(AccessibleRole::Button));
    match buttons.as_slice() {
        [button] if button.label == expected => Ok(()),
        _ => Err(format!("expected exactly one Filters header button named {expected:?}; found {:?}",
                         buttons.iter().map(|button| button.label.as_str()).collect::<Vec<_>>())),
    }
}

fn open_and_scroll_filters(hands: &mut dyn Operator) -> Result<(), String> {
    let close = Control::named("Close the Filters").inside_labelled(FILTER_CAPTION);
    let reset = Control::named("Reset Filters").inside_labelled(FILTER_CAPTION);
    hands.press(Control::starting("Filters").role(AccessibleRole::Button))?;
    let panel = hands.rect(SCROLLED_FILTERS).ok_or("Filters did not mount its scroll view")?;
    let in_panel = |op: &mut dyn Operator, control| {
        op.rect(control).is_some_and(|rect| in_view(panel, rect))
    };
    if !in_panel(hands, close) || in_panel(hands, reset) {
        return Err("the short panel did not put Close at the top and Reset below view".into());
    }
    hands.wheel_at(None, (panel.x + 4.0, panel.center().1), 0.0, -180.0)?;
    if !hands.shows(SCROLLED_FILTERS) || in_panel(hands, close) || in_panel(hands, reset) {
        return Err("the open panel did not scroll both Close and Reset out of view".into());
    }
    Ok(())
}

fn check_stale_filter_page(
    hands: &mut dyn Operator,
    library: &LibraryModel<'_>,
    narrowed: i32,
) -> Result<(), String> {
    let source = library.get_source_epoch();
    let before = library.get_local_search_request();
    let searches = harness_support::LIBRARY_SEARCHES.block();
    let mut muted = Muted::new(hands, Some(Mute::Forbidden("No Such Control")));
    let reply = put_filters_back(&mut muted);
    let asked = library.get_local_search_request();
    let observed = reply.as_ref().is_err_and(|why| why.starts_with("Reset Filters: no fresh search landed"))
        && muted.missed() == 1
        && muted.shows(SCROLLED_FILTERS)
        && !library.invoke_filters_active()
        && library.get_source_epoch() == source
        && asked != before && harness_support::search_landed() == before
        && library.get_matched_count() == narrowed;
    drop(searches);
    if !observed {
        return Err(format!("the new Reset result was held deliberately: request {before} to {asked}, reply {reply:?}"));
    }
    hands.wait_for("the released Reset search did not land", &mut || {
        !library.get_searching() && harness_support::search_landed() == asked
            && library.get_local_search_request() == asked && library.get_source_epoch() == source
    })?;
    hands.keys("Escape")?;
    if hands.shows(SCROLLED_FILTERS) || library.invoke_filters_active() {
        return Err("the retained filters panel did not close with its filters cleared".into());
    }
    require_filter_header(hands, "Filters")
}
