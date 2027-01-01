//! Scenarios: what follows a design that lands in the editor, the action it was loaded for and
//! the Design place.

use std::time::Duration;

use pleochroma_cut::{
    CuttingModeModel, EditorModel, LibraryModel, ParametersModel, SolverState,
    TemplateGalleryModel, harness_support,
};
use pleochroma_vault::{
    db::sqlite::Database,
    local::LOCAL_SOURCE_ID,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use slint::{ComponentHandle, Model};

use super::{Scenario, existing_install, main_window::select_top_tab_model};
use crate::support::{Ctx, app::pump, library_designs};

/// How long a load and what follows it may take.
const LANDS: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "cutting_action_on_a_recovered_library_design_still_runs",
            seed: existing_install,
            run: cutting_action_on_a_recovered_library_design_still_runs,
        },
        Scenario {
            name: "the_design_place_shows_after_the_first_refresh",
            seed: existing_install,
            run: the_design_place_shows_after_the_first_refresh,
        },
    ]
}

/// Stores a design whose design file cannot be read, with the cutting instructions `asc`
/// beside it.
fn seed_damaged(asc: &str) -> Result<(), String> {
    let path = harness_support::database_path();
    let db = Database::new(Some(&path.to_string_lossy())).map_err(|e| format!("{e:#}"))?;
    let entry = FacetingDiagramEntry {
        title: "Damaged Design".to_owned(),
        url: "local://design.psdd".to_owned(),
        design_id: String::new(),
    };
    let file = |name: &str, content: &[u8]| AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content: content.to_vec(),
    };
    let detail = FacetingDiagramDetail {
        attached_files: vec![
            file("design.asc", asc.as_bytes()),
            file("design.psdd", b"not a design"),
        ],
        ..FacetingDiagramDetail::default()
    };
    db.save_design(&entry, &detail, LOCAL_SOURCE_ID)
        .map_err(|e| format!("{e:#}"))?;
    Ok(())
}

/// "Start Cut Mode" on a library design whose `.psdd` is damaged still starts Cut Mode, and the
/// load says that the design was recovered.
fn cutting_action_on_a_recovered_library_design_still_runs(ctx: &mut Ctx<'_>) {
    let Some(design) = library_designs().into_iter().next() else {
        ctx.expect(false, "fixture", "there is no design to store");
        return;
    };
    if !ctx.relaunch_seeded("damaged-psdd", |_| seed_damaged(&design.asc)) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the library is listed", LANDS, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return;
    }
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "listed-row", "the library lists no row");
        return;
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the row is selected", LANDS, || {
        library.get_selected_entry_id() == row.id
    }) {
        return;
    }
    // No pump: a row that has rested for a moment opens by itself.
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_act_on_selected_design(2);
    let cutting = ui.global::<CuttingModeModel>();
    if !ctx.wait_for("Cut Mode opens", LANDS, || cutting.get_open()) {
        return;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().any(|message| {
            message
                .text
                .starts_with("The design file could not be read: 'design.psdd'")
                && message
                    .text
                    .ends_with("The library entry stays as it is.")
        }),
        "recovery-message",
        "the load of a recovered design does not say what happened to it",
    );
    ctx.expect_message(
        mark,
        "warning",
        "The design file could not be read: 'design.psdd' could not be opened",
    );
    ctx.check_health("cut mode of a recovered design");
}

/// New Design from a template, asked for on the Cutting Instructions, shows the Design place
/// with the new design already on it.
fn the_design_place_shows_after_the_first_refresh(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    select_top_tab_model(ctx.app, 1);
    pump(200);
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(1);
    editor.set_new_dialog_open(true);
    pump(200);
    let gallery = ui.global::<TemplateGalleryModel>();
    gallery.invoke_template_chosen(1);
    pump(100);
    if !ctx.expect(
        ui.get_active_tab() == 1,
        "landing-start",
        "the Cutting Instructions are not shown",
    ) {
        return;
    }
    // No pump from here to the reads: everything that follows the landing has run. The Create
    // callback is called directly because pressing the button would turn the event loop, and the
    // dialog's button is out of reach on the Cutting Instructions.
    gallery.invoke_create(
        editor.get_new_template_index(),
        gallery.get_gear_index(),
        gallery.get_material_index(),
        gallery.get_width_text(),
    );
    let shown = (ui.get_active_tab(), editor.get_solve_state());
    let rows = editor.get_tiers().row_count();
    let panel = ui.global::<ParametersModel>().get_panel_tab();
    ctx.expect(
        shown.0 == 0 && shown.1 != SolverState::Stale && rows > 0 && panel == 0,
        "landing-order",
        format!(
            "after Create: place {}, solve {:?}, {rows} tiers, panel tab {panel}",
            shown.0, shown.1
        ),
    );
    ctx.wait_for("the new design is solved", LANDS, || {
        editor.get_solve_state() == SolverState::Solved
    });
    ctx.check_health("new design from the Cutting Instructions");
}
