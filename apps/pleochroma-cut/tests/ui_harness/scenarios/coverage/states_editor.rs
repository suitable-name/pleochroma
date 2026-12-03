//! Editor states that the other click-through states do not reach.
//!
//! The Solid viewport's toolbar, the empty design, the "pending" Apply buttons, the tier form's
//! draft banners, the tier table's row actions and the library list's hover menu.
//!
//! Proves: in each state every enabled button, tab, check box and combo box of the scope is
//! pressed once and every field touched (the engine of `overlays.rs`), after the state's `open`
//! function reached the page the way a user does: model flags first, then opener or typing.
//!
//! Three helpers make these states reachable:
//!
//! * typing: `states_reach::type_into` sets a text field through its accessible set-value action,
//!   which fires the field's `edited` callback exactly as a keystroke does, so the "changes not
//!   applied yet" flags of the Apply buttons are up when the button is pressed;
//! * hovering: [`hover_first_row`] moves the pointer with `slint::Window::dispatch_event`
//!   (`PointerMoved`). The testing backend's `ElementHandle` has no hover call, but the window
//!   API reaches every `TouchArea.has-hover`, which shows a list row's "more actions" button;
//! * scrolling: `ElementHandle::scroll` moves a `ScrollView` so a field at the bottom of a dialog
//!   is inside the clip and therefore enumerated.

use super::{
    super::{Piece, dialogs, existing_install},
    overlay_states::{Base, NONE, State, deny, design_tab, edit_tab, inspector, press},
    overlays,
    rows_color::settle_design,
    state_pieces,
    states_reach::{library_list_open, type_into},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    coverage,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    ConcaveFormData, EditorModel, EditorTierItem, ExportModel, LibraryModel, ManipulateModel,
    OpticalModel, SolidPreviewModel, VerdictModel,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::WindowEvent};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The pieces of this file: one `overlay:editor-*:<state>` piece per state, and the Exporting
/// button check.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 6] = [
        ("editor-viewport", viewport_states),
        ("editor-empty", empty_design_states),
        ("editor-pending-applies", pending_apply_states),
        ("editor-tier-forms", tier_form_states),
        ("editor-tier-rows", tier_row_states),
        ("editor-list-rows", list_row_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all.push(Piece::new(
        "coverage_editor_exporting_button",
        existing_install,
        exporting_button,
    ));
    all.push(Piece::new(
        "coverage_optical_scintillation_checkbox",
        existing_install,
        optical_scintillation_checkbox,
    ));
    all
}

const DENY_KEBAB: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "generate previews",
        "GPU render: LibraryModel.generate_previews_for_entry renders the design's pictures",
    ),
    deny(
        DenyMatch::Contains,
        "compute tilt curves",
        "GPU render: LibraryModel.compute_tilt_curves_for_entry renders a tilt curve",
    ),
];

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Moves the pointer to the middle of the first library list row, so the row's hover-only
/// controls show, and returns that row's title. The list is unfolded first: at the passes'
/// 1366 px width the window folds the library onto its rail, and the rail has no rows.
fn hover_first_row(app: &HarnessApp) -> Option<String> {
    library_list_open(app);
    let library = app.ui().global::<LibraryModel>();
    let first = library.get_diagram_list().row_data(0)?;
    let title = first.title.to_string();
    // The selected row shows its "more actions" button without a pointer (the keyboard path);
    // the hover below is only the fallback.
    if library.get_selected_entry_id() != first.id {
        library.invoke_select_diagram(first.id);
        pump(300);
    }
    if app.main_view().has(&format!("More Actions for {title}")) {
        return Some(title);
    }
    // The row is looked up inside the list (another list-item of the same title would take the
    // pointer elsewhere) and located by its element's window position, the way `pointer_click`
    // does.
    let view = overlays::find_scope(app, "DiagramListView").unwrap_or_else(|| app.main_view());
    let row = view
        .controls()
        .into_iter()
        .find(|c| c.role == AccessibleRole::ListItem && c.label.starts_with(&title))?;
    let origin = row.handle.absolute_position();
    let size = row.handle.size();
    let window = app.ui().window();
    let button = format!("More Actions for {title}");
    // The pointer leaves the window first (so no earlier hover or a tooltip's popup state is
    // left over), then visits points of the row, each reached by two moves a pixel apart (a
    // `TouchArea` sets `has-hover` on any move inside it; the second move covers a first one
    // that only registered the pointer), with mock time advancing so the `if` that shows the
    // button is instantiated.
    window.dispatch_event(WindowEvent::PointerExited);
    pump(50);
    let points = [
        (size.width * 0.5, size.height * 0.5),
        (size.width * 0.9, 12.0),
        (size.width * 0.5, 8.0),
        (size.width * 0.25, size.height * 0.75),
    ];
    for (x, y) in points {
        for step in [0.0, 1.0] {
            let at = slint::LogicalPosition::new(origin.x + x + step, origin.y + y);
            window.dispatch_event(WindowEvent::PointerMoved { position: at });
            pump(120);
        }
        if app.main_view().has(&button) {
            return Some(title);
        }
    }
    println!(
        "ui-harness:   library row {title:?}: the pointer at ({}, {}) size ({}, {}) did not show {button:?}; window {:?}, covering the row's middle: {:?}",
        origin.x,
        origin.y,
        size.width,
        size.height,
        window.size().to_logical(window.scale_factor()),
        elements_at(
            &app.main_view().root,
            size.width.mul_add(0.5, origin.x),
            size.height.mul_add(0.5, origin.y)
        )
    );
    Some(title)
}

/// The elements of `root` whose rectangle holds the point `(x, y)` and that can take the pointer
/// or hold a popup (type name `#id`), front-most last: what a failed hover reports, so the next
/// run names whatever sits over the row.
fn elements_at(root: &uiprobe::ElementHandle, x: f32, y: f32) -> Vec<String> {
    let mut found = Vec::new();
    let _: Option<()> = root.visit_descendants(|element| {
        let p = element.absolute_position();
        let s = element.size();
        let inside = x >= p.x && y >= p.y && x <= p.x + s.width && y <= p.y + s.height;
        let name = element.type_name().map_or_default(|n| n.to_string());
        let takes_pointer = [
            "TouchArea",
            "FocusScope",
            "PopupWindow",
            "Flickable",
            "Menu",
        ]
        .iter()
        .any(|kind| name.contains(kind))
            || element
                .bases()
                .is_some_and(|mut bases| bases.any(|b| b.contains("TouchArea")));
        if inside && takes_pointer && s.width > 0.0 && s.height > 0.0 {
            let id = element.id().map_or_default(|i| i.to_string());
            found.push(format!("{name} #{id} {}x{}", s.width, s.height));
        }
        std::ops::ControlFlow::Continue(())
    });
    found.truncate(25);
    found
}

/// Waits (real time, up to 8 s) until no solve runs, so a late refresh does not overwrite what a
/// state sets on the models afterwards.
fn wait_settled(app: &HarnessApp) {
    let editor = app.ui().global::<EditorModel>();
    let _ = wait_until(Duration::from_secs(8), || !editor.get_solve_running());
    pump(400);
}

// ---------------------------------------------------------------------------------------------
// Solid viewport
// ---------------------------------------------------------------------------------------------

/// The Diagram mode's pills (Reset View, Crown, Pavilion, Profile), the Cut slider and the cut
/// badge of a clean traced picture.
fn viewport_states() -> Vec<State> {
    vec![
        State {
            name: "Solid viewport, Diagram mode",
            base: Base::Design,
            scope: Some("SolidViewportView"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                wait_settled(a);
                a.ui().global::<SolidPreviewModel>().set_view_mode(3);
                pump(300);
            },
        },
        State {
            name: "Solid viewport, Cut slider",
            base: Base::Design,
            scope: Some("SolidViewportView"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                wait_settled(a);
                // The slider shows when the design has cutting steps and a solid; Rust writes the
                // step count on every replan, so the harness writes a count of its own.
                let model = a.ui().global::<SolidPreviewModel>();
                model.set_cut_step_count(6);
                model.set_has_solid(true);
                model.set_cut_position(3.0);
                model.set_cut_label("After P2 (3 of 6)".into());
                pump(300);
            },
        },
        State {
            name: "Solid viewport, pick mode armed",
            base: Base::Design,
            scope: Some("SolidViewportView"),
            deny: NONE,
            open: pick_mode_armed,
        },
        State {
            name: "Solid viewport, vanished-facet notice",
            base: Base::Design,
            scope: Some("SolidViewportView"),
            deny: NONE,
            open: |a| {
                edit_tab(a);
                // The first verdict of a design hides a notice written before it (it only sets
                // the baseline, `verdict::notice_change`), so the state waits for the verdict of
                // the template's solve, not only for the solve. A later verdict on the same
                // design (the frame of the picture asks for one) repeats it and changes nothing.
                settle_design(a.ui());
                let verdict = a.ui().global::<VerdictModel>();
                // The problem banner has the slot before the notice (`VanishNoticeState.shown`)
                // and shows for a design with a Problem once its verdict has landed. Its own
                // cross closes it, and the app remembers that for the problem it words. Since
                // this state waits for the verdict, its pass listed the controls without the
                // notice (the runs of 2026-12-01 12:42 and 15:23); what held the notice back
                // is reported by the press in `reach_presses::edit_banners`.
                verdict.invoke_problem_banner_dismiss();
                // The notice shows after a verdict that cut facets away; the harness writes the
                // properties the verdict presenter writes.
                verdict.set_vanish_notice_text("This cut away Pavilion Main.".into());
                verdict.set_vanish_notice_tier(0);
                verdict.set_vanish_notice_tier_label("Pavilion Main".into());
                verdict.set_vanish_notice_shown(true);
                pump(300);
            },
        },
        State {
            name: "Design, clean traced picture, stone cut back",
            base: Base::Design,
            scope: Some("LiveCutBadge"),
            deny: NONE,
            open: |a| {
                design_tab(a);
                wait_settled(a);
                // A clean traced picture (Path-Traced without the Solid layer) has no Cut To
                // slider; the badge beside Show says the stone is cut back while the cut is not on
                // Finished. Step 0 exists in every design that has a tier.
                let model = a.ui().global::<SolidPreviewModel>();
                model.set_view_mode(1);
                pump(300);
                model.set_cut_step_count(6);
                model.set_tier_cutoff(0);
                model.set_cut_label("After P1 (1 of 6)".into());
                pump(300);
            },
        },
    ]
}

/// Selects Lower Girdle, makes it meet the named facets Pavilion Main and Girdle (so the tier
/// form shows its Meet Point row) and, once the solve is over, writes the row's state, chip and
/// note the way Rust does for a tier with that pick state.
pub(super) fn meet_point_row(a: &HarnessApp, state: i32, chip: &str, note: &str) {
    inspector(a, 0);
    wait_settled(a);
    let editor = a.ui().global::<EditorModel>();
    let Some((row, item)) = editor
        .get_tiers()
        .iter()
        .enumerate()
        .find(|(_, tier)| tier.name.as_str() == "Lower Girdle")
    else {
        return;
    };
    let Ok(index) = i32::try_from(row) else {
        return;
    };
    editor.set_selected_tier_index(index);
    pump(200);
    editor.invoke_save_tier(
        index,
        item.angle_full,
        1,
        "Pavilion Main, Girdle".into(),
        item.name,
        item.indices_full,
    );
    wait_settled(a);
    editor.set_meet_pick_state(state);
    editor.set_meet_pick_chip(chip.into());
    editor.set_meet_pick_note(note.into());
    pump(300);
}

/// The Meet Point row open on Lower Girdle, then pick mode armed the way the row's button does,
/// and the rings waited for (the frame that places them lands on the render thread).
fn pick_mode_armed(a: &HarnessApp) {
    meet_point_row(a, 0, "", "");
    let manipulate = a.ui().global::<ManipulateModel>();
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    let _ = wait_until(Duration::from_secs(20), || {
        manipulate.get_pick_rings().row_count() > 0
    });
    pump(300);
}

/// The picture toolbar's Export button while an export is running ("Exporting..."): the overlay
/// passes deny the plain label "Export", so the press is made here. Proves the button brings the
/// export window back (`ExportModel.is_open`) instead of opening the Export menu.
fn exporting_button(ctx: &mut Ctx<'_>) {
    if let Err(message) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design)
    {
        ctx.report.add_simple(
            "-",
            "launch",
            format!("exporting button: cannot start: {message}"),
        );
        return;
    }
    design_tab(ctx.app);
    ctx.app.ui().global::<ExportModel>().set_is_exporting(true);
    pump(300);
    let pressed = press(ctx.app, "Exporting...", None);
    ctx.expect(
        pressed,
        "exporting-button",
        "the picture toolbar shows no \"Exporting...\" button while ExportModel.is_exporting is set",
    );
    if pressed {
        let opened = ctx.app.ui().global::<ExportModel>().get_is_open();
        ctx.expect(
            opened,
            "exporting-button-effect",
            "pressing the Exporting... button did not open the export window",
        );
        let menu = ctx.app.main_view().has("Export Menu");
        ctx.expect(
            !menu,
            "exporting-button-menu",
            "the Exporting... button opened the Export menu instead of the export window",
        );
    }
    ctx.check_health("exporting button");
}

/// The Optical Diagnostics panel's Scintillation check box: it is a control of the picture's
/// panel, found by its accessible label, and each press flips `OpticalModel.scintillation` (the
/// layer the overlay controller reads to trace the five yaw poses).
fn optical_scintillation_checkbox(ctx: &mut Ctx<'_>) {
    if let Err(message) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design)
    {
        ctx.report.add_simple(
            "-",
            "launch",
            format!("optical scintillation checkbox: cannot start: {message}"),
        );
        return;
    }
    design_tab(ctx.app);
    // The panel (and the toolbar button that opens it) exists only in Path-Traced mode; the app
    // starts the picture in Solid.
    ctx.app.ui().global::<SolidPreviewModel>().set_view_mode(1);
    pump(300);
    ctx.app.ui().global::<OpticalModel>().set_panel_open(true);
    pump(300);
    // The global handle borrows the app, so each read takes a fresh one and drops it before
    // `ctx.expect` borrows `ctx` mutably.
    let scintillation = |ctx: &Ctx<'_>| ctx.app.ui().global::<OpticalModel>().get_scintillation();
    let pressed = press(ctx.app, "Scintillation layer", None);
    if ctx.expect(
        pressed,
        "optical-scintillation-checkbox",
        "the Optical Diagnostics panel shows no \"Scintillation layer\" check box",
    ) {
        let on = scintillation(ctx);
        ctx.expect(
            on,
            "optical-scintillation-on",
            "pressing the Scintillation check box did not switch the layer on",
        );
        press(ctx.app, "Scintillation layer", None);
        let on = scintillation(ctx);
        ctx.expect(
            !on,
            "optical-scintillation-off",
            "pressing the Scintillation check box again did not switch the layer off",
        );
    }
    ctx.check_health("optical scintillation checkbox");
}

// ---------------------------------------------------------------------------------------------
// The empty design
// ---------------------------------------------------------------------------------------------

/// The Design place over an empty design, made by the Empty template's Create.
fn empty_design_states() -> Vec<State> {
    vec![State {
        name: "Design place, empty design",
        base: Base::Startup,
        scope: None,
        deny: NONE,
        open: |a| {
            let ui = a.ui();
            let editor = ui.global::<EditorModel>();
            editor.set_new_template_index(0);
            editor.set_new_dialog_open(true);
            pump(200);
            // Template 0 ("Empty") is the Empty form's create, not a gallery card's: the
            // gallery's Create has no template spec for index 0 and returns without a design.
            editor.invoke_new_design_create(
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
            let _ = wait_until(Duration::from_secs(15), || editor.get_has_design());
            edit_tab(a);
            wait_settled(a);
        },
    }]
}

// ---------------------------------------------------------------------------------------------
// Pending Apply buttons and the printed proportions
// ---------------------------------------------------------------------------------------------

/// The Design settings, the Preform tab and the metadata editor with values typed that differ from
/// the design's, then their Apply buttons pressed with the "changes not applied yet" marker up.
fn pending_apply_states() -> Vec<State> {
    vec![
        State {
            name: "Design settings, edited values",
            base: Base::Design,
            scope: Some("EditorDesignSettings"),
            deny: NONE,
            open: design_settings_edited,
        },
        State {
            name: "Inspector: Preform, edited values",
            base: Base::Design,
            scope: Some("EditorInspector"),
            deny: NONE,
            open: preform_edited,
        },
        State {
            name: "Metadata editor, scrolled to the volume",
            base: Base::Library,
            scope: Some("MetadataEditorDialog"),
            deny: NONE,
            open: |a| {
                a.ui()
                    .global::<LibraryModel>()
                    .set_metadata_editor_open(true);
                pump(300);
                // The volume is the last field of the form; the form scrolls, and a field
                // outside the clip is not enumerated.
                if let Some(view) = overlays::find_scope(a, "MetadataEditorDialog") {
                    view.root.scroll(0.0, -4000.0);
                    pump(300);
                }
            },
        },
    ]
}

/// The Design sheet (opened with "Edit Design Settings"): gear (Other), title and details and the
/// printed proportions typed (each field applies on Enter or when it is left, so there are no
/// Apply buttons), then the symmetry order picked, which shows its inline confirm with "Apply
/// Symmetry" and "Cancel Symmetry Change".
fn design_settings_edited(a: &HarnessApp) {
    edit_tab(a);
    wait_settled(a);
    let editor = a.ui().global::<EditorModel>();
    editor.set_gear_index(6);
    pump(250);
    // The sheet is a popup of the Design section: open it the way a user does.
    let _ = press(a, "Edit Design Settings", None);
    pump(300);
    let typed = [
        ("Custom Gear Teeth", "100"),
        ("Design Title", "Harness title"),
        ("Extra Header Lines", "Harness note"),
        ("Footnotes", "Harness footnote"),
        ("Gear Reference Angle in Degrees", "1"),
        ("Printed Volume over Width Cubed", "0.5"),
        ("Printed Length over Width", "1.1"),
        ("Printed Crown Height over Width", "0.3"),
        ("Printed Pavilion Height over Width", "0.4"),
        ("Printed Total Height over Width", "0.7"),
    ];
    for (label, text) in typed {
        let _ = type_into(a, label, text);
    }
    // The symmetry order "4" is a segment of the Symmetry Order group; the pick starts a change
    // that shows its inline confirm. Cancel first (the next press, Apply, rebuilds the design).
    if press(a, "4", None) {
        pump(250);
        if press(a, "Cancel Symmetry Change", None) {
            pump(150);
        }
        if press(a, "4", None) {
            pump(250);
            let _ = press(a, "Apply Symmetry", None);
        }
    }
}

/// The Preform tab: shape sizes and the yield inputs typed, then Apply Preform pressed (its
/// reader label says "changes not applied yet" while the marker is up). The yield inputs have no
/// Apply button: Enter or leaving the field applies them.
fn preform_edited(a: &HarnessApp) {
    inspector(a, 1);
    let typed = [
        ("Half-Width (Model Units, Girdle Half-Width = 1)", "1.3"),
        ("Length / Width (Ratio)", "1.5"),
        ("Depth (Model Units, Girdle Half-Width = 1)", "1.2"),
        ("Girdle Y-Offset (mm)", "0.1"),
        ("Girdle Diameter (mm)", "6.5"),
        ("Specific Gravity Override", "3.5"),
    ];
    for (label, text) in typed {
        let _ = type_into(a, label, text);
    }
    if press(a, "Apply Preform, changes not applied yet", None) {
        coverage::record_site_id("PreformTab::tip-button-preform-pending");
    }
}

// ---------------------------------------------------------------------------------------------
// The tier form
// ---------------------------------------------------------------------------------------------

/// A concave tier as the inspector's form hands it to `EditorModel.save_concave_tier`.
fn concave_data(name: &str, angle: &str) -> ConcaveFormData {
    ConcaveFormData {
        name: name.into(),
        angle_deg: angle.into(),
        indices: "0, 24, 48, 72".into(),
        tool: "CYL".into(),
        diameter_ratio: "0.25".into(),
        ..Default::default()
    }
}

/// The draft banner (the selection moved on over a value the design refuses, or over a new
/// concave tier's draft), the tier-changed-under-the-draft banner,
/// Remove Relation (a tier that follows another), and the same two banners of the concave form.
#[expect(
    clippy::too_many_lines,
    reason = "one table of states: each entry is a name, a scope and the steps that open it"
)]
fn tier_form_states() -> Vec<State> {
    let scope = Some("EditorInspector");
    vec![
        State {
            name: "Tier form, draft kept while the selection moved",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                inspector(a, 0);
                // A value the design refuses (an angle beyond 90 degrees): a value it takes is
                // applied when the selection moves on, and no notice appears.
                let _ = type_into(a, "Angle in Degrees", "95");
                a.ui().global::<EditorModel>().set_selected_tier_index(1);
                pump(300);
            },
        },
        State {
            name: "Tier form, tier changed under the draft",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                inspector(a, 0);
                let _ = type_into(a, "Angle in Degrees", "33.3");
                let _ = dialogs::nudge_first_tier(a.ui());
                pump(400);
            },
        },
        State {
            // Meets on Center Point: no value row, and the choice carries its own hint.
            name: "Tier form, Meets on Center Point",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| tier_on_meets(a, 6, "", false),
        },
        State {
            // Girdle with the unit switch on "%": the field holds the number only.
            name: "Tier form, Meets Girdle in percent",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| tier_on_meets(a, 4, "2", true),
        },
        State {
            // Girdle with the unit switch on "mm".
            name: "Tier form, Meets Girdle in millimeters",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| tier_on_meets(a, 4, "0.14", false),
        },
        State {
            name: "Tier form, tier that follows a relation",
            base: Base::Design,
            scope,
            deny: NONE,
            open: tier_following_relation,
        },
        State {
            name: "Tier form, Meet Point row, no corner picked",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    0,
                    "",
                    "No corner picked: Lower Girdle meets the shallowest point where its named facets meet.",
                );
            },
        },
        State {
            name: "Tier form, Meet Point row, corner picked",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    1,
                    "Pavilion Main \u{b7} Girdle \u{b7} Pavilion Main",
                    "Lower Girdle is cut until it reaches the corner where Pavilion Main, Girdle and Pavilion Main meet. The pick follows that corner when angles change.",
                );
            },
        },
        State {
            name: "Tier form, Meet Point row, picked corner dormant",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    2,
                    "Pavilion Main \u{b7} Girdle \u{b7} Pavilion Main",
                    "The pick is kept but the Meets setting no longer names its facets.",
                );
            },
        },
        State {
            name: "Tier form, Meet Point row, corner cut away",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    3,
                    "corner cut away",
                    "The picked corner is cut away before Lower Girdle is cut. Lower Girdle still passes through that point, but there is no corner to stop at.",
                );
            },
        },
        State {
            name: "Tier form, Meet Point row, corner lost",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    4,
                    "corner lost",
                    "The picked corner no longer exists: its facets no longer meet in one point. Lower Girdle meets the shallowest point of Pavilion Main and Girdle until you pick again.",
                );
            },
        },
        State {
            // A picked tier whose solve has not landed (`MeetPickRowState::Solving`, code 5): the
            // chip reads "Solving..." in the plain tone and the button stays "Pick...".
            name: "Tier form, Meet Point row, solving",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                meet_point_row(
                    a,
                    5,
                    "Solving\u{2026}",
                    "The design is being solved. This row shows how the picked corner stands when the solve is done.",
                );
            },
        },
        State {
            name: "Concave form, draft kept while the selection moved",
            base: Base::Design,
            scope,
            deny: NONE,
            open: |a| {
                inspector(a, 0);
                a.ui().global::<EditorModel>().invoke_add_concave_tier();
                pump(300);
                let _ = type_into(a, "Facet Name", "Harness draft");
                a.ui().global::<EditorModel>().set_selected_tier_index(0);
                pump(300);
            },
        },
        State {
            name: "Concave form, tier changed under the draft",
            base: Base::Design,
            scope,
            deny: NONE,
            open: concave_changed_under_draft,
        },
        State {
            name: "Concave form, cone tool",
            base: Base::Design,
            scope,
            deny: NONE,
            open: concave_cone_selected,
        },
    ]
}

/// The Tier form on the second tier with its Meets set to `kind` (a form kind, 0 to 6), `text`
/// and, for a girdle or table value, the unit `share` (percent of the stone's width). The model is
/// `in`, Rust-owned: the row is patched, then the selection moves from tier 1 to tier 2 so the
/// form loads it clean (the form is not dirty, so nothing is applied or asked).
fn tier_on_meets(a: &HarnessApp, kind: i32, text: &str, share: bool) {
    inspector(a, 0);
    wait_settled(a);
    let editor = a.ui().global::<EditorModel>();
    let rows = editor.get_tiers();
    let Some(mut row) = rows.row_data(1) else {
        return;
    };
    row.constraint_kind = kind;
    row.constraint_text = text.into();
    row.constraint_share = share;
    editor.set_selected_tier_index(0);
    pump(200);
    rows.set_row_data(1, row);
    editor.set_selected_tier_index(1);
    pump(300);
}

/// A saved concave tier cut with a cone, selected: the form's "Tool Included Angle in Degrees"
/// is enabled only for a cone or a disc, and the form's tool is private to the inspector, so it
/// is reached by loading such a tier.
fn concave_cone_selected(a: &HarnessApp) {
    inspector(a, 0);
    let editor = a.ui().global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    let cone = ConcaveFormData {
        tool: "CON".into(),
        tool_angle_deg: "60".into(),
        ..concave_data("Harness cone", "-40")
    };
    editor.invoke_save_concave_tier(-1, cone);
    if !wait_until(Duration::from_secs(8), || {
        editor.get_tiers().row_count() > before
    }) {
        return;
    }
    pump(300);
    let position = i32::try_from(editor.get_tiers().row_count()).unwrap_or(1) - 1;
    editor.set_selected_tier_index(position);
    editor.set_inspector_height(2400.0);
    pump(300);
}

/// A linked step series made from tier 0 ("Steps / Mirror" with "Keep Linked": every tier after
/// the first follows the first), then a following tier selected, so the Tier form shows its
/// relation and "Remove Relation". Typing a relation into a tier through `save_tier` does not
/// show it within the waits, so the linked series is used.
fn tier_following_relation(a: &HarnessApp) {
    inspector(a, 0);
    wait_settled(a);
    let editor = a.ui().global::<EditorModel>();
    let Some(first) = editor.get_tiers().row_data(0) else {
        return;
    };
    let digits: String = first
        .angle_full
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let Ok(angle) = digits.parse::<f64>() else {
        return;
    };
    let indices = first
        .indices_full
        .replace(',', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(",");
    a.ui()
        .global::<pleochroma_cut::RelationModel>()
        .invoke_generate_step_series_linked(
            "L".into(),
            format!("{:.2}", angle + 3.0).into(),
            "1.5".into(),
            3,
            indices.as_str().into(),
            "".into(),
        );
    let following = || {
        editor
            .get_tiers()
            .iter()
            .position(|row| !row.relation_text.is_empty())
    };
    let _ = wait_until(Duration::from_secs(8), || following().is_some());
    if let Some(row) = following().and_then(|row| i32::try_from(row).ok()) {
        editor.set_selected_tier_index(row);
        pump(300);
    }
}

/// A saved concave tier selected, a name typed over it, then the tier re-saved with another angle
/// (what a drag would do): the form keeps the draft and says the design changed.
fn concave_changed_under_draft(a: &HarnessApp) {
    inspector(a, 0);
    let editor = a.ui().global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    editor.invoke_save_concave_tier(-1, concave_data("Harness", "-40"));
    let added = wait_until(Duration::from_secs(8), || {
        editor.get_tiers().row_count() > before
    });
    if !added {
        return;
    }
    pump(300);
    let position = i32::try_from(editor.get_tiers().row_count()).unwrap_or(1) - 1;
    editor.set_selected_tier_index(position);
    pump(300);
    let _ = type_into(a, "Facet Name", "Harness draft");
    editor.invoke_save_concave_tier(position, concave_data("Harness", "-41"));
    pump(500);
}

// ---------------------------------------------------------------------------------------------
// The tier table
// ---------------------------------------------------------------------------------------------

/// Writes the row flags that make every row action show (the model is `in`, Rust-owned, and the
/// handlers behind the menu items work on the real design): row 0 offers Adopt, Pin, Add Anchor,
/// Complete Orbit and Detach, row 1 offers Reattach.
fn prepare_action_rows(a: &HarnessApp) {
    edit_tab(a);
    wait_settled(a);
    let editor = a.ui().global::<EditorModel>();
    // Pin needs the mast of the design's last solve (`adopt::pinnable_mast`). The template's
    // worker stores it before `solve_state` reads "solved", so wait for that state, not only for
    // the solve to stop running.
    let _ = wait_until(Duration::from_secs(15), || {
        editor.get_solve_state().as_str() == "solved"
    });
    let count = editor.get_tiers().row_count();
    // The section header folds the table and unfolds it again (two presses).
    let header = format!("TIERS ({count})");
    let _ = press(a, &header, None);
    let _ = press(a, &header, None);
    editor.set_tier_table_collapsed(false);
    let rows: Vec<EditorTierItem> = editor
        .get_tiers()
        .iter()
        .enumerate()
        .map(|(index, mut row)| {
            row.strategy_is_uncertain = false;
            row.kind = 0;
            match index % 3 {
                0 => {
                    row.constraint_kind = 0;
                    row.needs_anchor = true;
                    row.imported_meet_text = "meets tier 2".into();
                    row.orbit_status = "3/4 orbit".into();
                    row.orbit_incomplete = true;
                    row.is_detached = false;
                }
                1 => {
                    row.orbit_status = "orbit x4".into();
                    row.orbit_incomplete = false;
                    row.is_detached = true;
                }
                _ => {
                    row.constraint_kind = 0;
                    row.orbit_status = "orbit x4".into();
                    row.orbit_incomplete = false;
                    row.is_detached = false;
                }
            }
            row
        })
        .collect();
    editor.set_tiers(ModelRc::new(VecModel::from(rows)));
    pump(400);
}

/// The "..." menu of a tier row ("Actions for Tier N"): every action a row can offer is an item of
/// it (Adopt, Pin, Add Anchor, Complete orbit, Detach or Reattach, move, Duplicate, Add to
/// Selection, Surface Finish, Delete), and its Surface Finish page; plus the tier list's own
/// menu ("Tier List Menu": Adopt All, Select) and the Add Tier menu ("Add Tier Menu").
fn tier_row_states() -> Vec<State> {
    vec![
        State {
            name: "Tier table, row menu (Adopt, Pin, Add Anchor, Complete orbit, Detach)",
            base: Base::Design,
            scope: Some("EditorTierTable"),
            deny: NONE,
            open: |a| {
                prepare_action_rows(a);
                let _ = press(a, "Actions for Tier 1", None);
                pump(250);
            },
        },
        State {
            name: "Tier table, row menu (Reattach)",
            base: Base::Design,
            scope: Some("EditorTierTable"),
            deny: NONE,
            open: |a| {
                prepare_action_rows(a);
                let _ = press(a, "Actions for Tier 2", None);
                pump(250);
            },
        },
        State {
            name: "Tier table, row menu, Surface Finish page",
            base: Base::Design,
            scope: Some("EditorTierTable"),
            deny: NONE,
            open: |a| {
                prepare_action_rows(a);
                if press(a, "Actions for Tier 1", None) {
                    let _ = press(a, "Surface Finish", None);
                    pump(250);
                }
            },
        },
        State {
            name: "Tier table, list menu",
            base: Base::Design,
            scope: Some("TierTableToolbar"),
            deny: NONE,
            open: |a| {
                prepare_action_rows(a);
                let _ = press(a, "Tier List Menu", None);
                pump(250);
            },
        },
        State {
            name: "Tier table, Add Tier menu",
            base: Base::Design,
            scope: Some("TierTableToolbar"),
            deny: NONE,
            open: |a| {
                prepare_action_rows(a);
                let _ = press(a, "More Ways to Add a Tier", None);
                pump(250);
            },
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// The library list
// ---------------------------------------------------------------------------------------------

/// The hover-only controls of a library list row: the "more actions" button and its menu, then the
/// tag chips and the New Tag field (reached through the menu's Add Tag).
fn list_row_states() -> Vec<State> {
    let scope = Some("DiagramListView");
    vec![
        State {
            name: "Library row, more-actions menu",
            base: Base::Library,
            scope,
            deny: DENY_KEBAB,
            open: |a| {
                if let Some(title) = hover_first_row(a) {
                    let _ = press(a, &format!("More Actions for {title}"), None);
                }
            },
        },
        State {
            name: "Library row, tag chips and the New Tag field",
            base: Base::Library,
            scope,
            deny: DENY_KEBAB,
            open: |a| {
                let library = a.ui().global::<LibraryModel>();
                let Some(row) = library.get_diagram_list().row_data(0) else {
                    return;
                };
                library.invoke_add_tag_to_entry(row.id, "harness".into());
                let _ = wait_until(Duration::from_secs(8), || {
                    library
                        .get_diagram_list()
                        .row_data(0)
                        .is_some_and(|row| row.tags.row_count() > 0)
                });
                pump(300);
                if let Some(title) = hover_first_row(a)
                    && press(a, &format!("More Actions for {title}"), None)
                {
                    let _ = press(a, "Add Tag", None);
                }
            },
        },
        State {
            name: "Library list, filter bar",
            base: Base::Library,
            scope,
            deny: DENY_KEBAB,
            open: |a| {
                // The bar above the list ("Showing ... Clear") shows while the just-imported
                // filter holds ids, as after an import; its Clear empties it.
                let library = a.ui().global::<LibraryModel>();
                let ids: Vec<i32> = library
                    .get_diagram_list()
                    .iter()
                    .map(|row| row.id)
                    .collect();
                library.set_recent_import_filter(ModelRc::new(VecModel::from(ids)));
                library.set_id_filter_label("Showing a harness filter.".into());
                library_list_open(a);
            },
        },
    ]
}
