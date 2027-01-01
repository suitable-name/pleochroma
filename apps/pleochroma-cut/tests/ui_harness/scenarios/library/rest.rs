//! Scenario: only the row the selection rests on opens in the editor.

use super::ensure_library_open;
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{EditorModel, LibraryModel, ViewportModel, harness_support};
use slint::{ComponentHandle, Model};
use std::{cell::RefCell, time::Duration};

/// How long a design is waited for.
const OPEN_BOUND: Duration = Duration::from_secs(30);

/// Two rows selected within one rest open the second alone, and a design made within a rest is
/// not replaced by the row selected before it.
pub(super) fn only_the_last_selected_row_opens(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let list = library.get_diagram_list();
    let mut rows = list.iter();
    let (Some(first), Some(second)) = (rows.next(), rows.next()) else {
        ctx.expect(false, "library-rest", "the library has no two rows");
        return;
    };

    // Every design the editor held from here on, in order.
    let held = RefCell::new(vec![harness_support::editor_design_dump()]);
    let sample = || {
        let dump = harness_support::editor_design_dump();
        if held.borrow().last() != Some(&dump) {
            held.borrow_mut().push(dump);
        }
        held.borrow().len()
    };

    library.invoke_select_diagram(first.id);
    library.invoke_select_diagram(second.id);
    if !ctx.wait_for("the rested row opens", OPEN_BOUND, || {
        sample() == 2 && viewport.get_view_owner() == 1
    }) {
        return;
    }
    pump(600);
    let opened = sample();
    ctx.expect(
        opened == 2,
        "library-rest",
        format!("{} designs were opened for two quick selections", opened - 1),
    );

    // The first row alone brings another design: the one opened above was the second's.
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for("the first row opens on its own", OPEN_BOUND, || sample() == 3) {
        return;
    }

    library.invoke_select_diagram(second.id);
    ui.global::<EditorModel>().invoke_new_design_create(
        1,
        "1.5".into(),
        "1.0".into(),
        "1.5".into(),
        0,
        "96".into(),
        "8".into(),
        true,
        0,
        0,
    );
    if !ctx.wait_for("the new design arrives", OPEN_BOUND, || sample() == 4) {
        return;
    }
    pump(600);
    let after = sample();
    ctx.expect(
        after == 4,
        "library-rest",
        "the row selected before replaced the new design",
    );
}
