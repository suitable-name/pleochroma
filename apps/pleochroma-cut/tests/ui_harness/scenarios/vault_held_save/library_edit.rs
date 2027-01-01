//! Scenarios: the design's library entry is edited while its Save is being prepared, and the
//! entry is edited and deleted while another thread holds the library.

use std::{fs, path::Path, time::Duration};

use pleochroma_cut::{
    DiagramItem, EditorModel, LibraryModel, MainWindow, ViewportModel,
    gui::harness_design_revision, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{AttachmentBlob, AttachmentRole, DesignExtras, DesignMetadata, LoadedDesign,
        design_from_str, design_to_string},
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};

use super::{
    super::{
        Scenario,
        editor::{Card, duplicate_first_tier, show_edit_tab, template_design, tier_count},
        existing_install,
        files::save_as,
        main_window::select_top_tab,
    },
    HOLD_LIMIT, event_loop_marker, expect_no_window_thread_work, select_saved_row,
};
use crate::support::{Ctx, app::pump, driving, library_designs, reach};
use uiprobe::AccessibleRole;

/// The title the entry gets while the Save waits.
const NEW_TITLE: &str = "Harness Renamed While Saving";
const OLD_TITLE: &str = "Harness Original Save Title";
const FILE_ID: &str = "55555555-5555-4555-8555-555555555555";
const OLD_TAG: &str = "Before Hold";
const HELD_TAG: &str = "Held Save";
const SAVE_STEM: &str = "renamed-held";
const ROW_ASC: &str = "renamed-held.asc";

fn fixture_pdf() -> AttachmentBlob {
    AttachmentBlob::new("bench.pdf", AttachmentRole::Pdf, b"%PDF-held-save-control".to_vec())
}

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_library_edit_during_a_save_reaches_the_file",
            seed: existing_install,
            run: a_library_edit_during_a_save_reaches_the_file,
        },
        Scenario {
            name: "an_edit_returns_from_a_held_library_view_only_with_a_design_to_return_to",
            seed: existing_install,
            run: an_edit_returns_from_a_held_library_view_only_with_a_design_to_return_to,
        },
        Scenario {
            name: "library_edits_do_not_wait_for_a_held_library",
            seed: existing_install,
            run: library_edits_do_not_wait_for_a_held_library,
        },
        Scenario {
            name: "a_delete_is_asked_and_done_while_the_library_is_busy",
            seed: existing_install,
            run: a_delete_is_asked_and_done_while_the_library_is_busy,
        },
        Scenario {
            name: "two_quick_edits_keep_their_order",
            seed: existing_install,
            run: two_quick_edits_keep_their_order,
        },
        Scenario {
            name: "the_open_design_follows_an_edit_of_its_row",
            seed: existing_install,
            run: the_open_design_follows_an_edit_of_its_row,
        },
    ]
}

/// How long a queued edit may take to show in the list.
const LANDS: Duration = Duration::from_secs(15);

/// A design saved from a template, listed and selected; `None` records the finding.
fn saved_design(ctx: &mut Ctx<'_>, file: &str) -> Option<(MainWindow, DiagramItem)> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, &format!("{file}.{DESIGN_EXTENSION}"))?;
    let ui = ctx.app.ui().clone_strong();
    if !select_saved_row(ctx, &ui) {
        return None;
    }
    pump(500);
    let row = ui.global::<LibraryModel>().get_diagram_list().row_data(0)?;
    Some((ui, row))
}

/// The listed row `id`.
fn listed(ui: &MainWindow, id: i32) -> Option<DiagramItem> {
    ui.global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .find(|row| row.id == id)
}

fn tags(ui: &MainWindow, id: i32) -> Vec<String> {
    listed(ui, id).map_or_else(Vec::new, |row| {
        row.tags.iter().map(String::from).collect()
    })
}

/// A planner mark, a tag and a rename return while the library is held; all land afterwards.
fn library_edits_do_not_wait_for_a_held_library(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = saved_design(ctx, "held-edits") else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    library.invoke_toggle_planner_excluded(row.id);
    library.invoke_add_tag_to_entry(row.id, "Held".into());
    library.invoke_rename_diagram(row.id, NEW_TITLE.into());
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "edit-window-thread",
        "an edit waited for the design library",
    );
    expect_no_window_thread_work(ctx);
    drop(hold);
    ctx.wait_for("the three edits show in the list", LANDS, || {
        listed(&ui, row.id).is_some_and(|now| {
            now.planner_excluded != row.planner_excluded && now.title == NEW_TITLE
        }) && tags(&ui, row.id) == ["Held"]
    });
    ctx.check_health("library edits with the library held");
}

/// The question and the delete both wait in the write queue, not on the window thread.
fn a_delete_is_asked_and_done_while_the_library_is_busy(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = saved_design(ctx, "held-delete") else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    library.invoke_delete_diagram();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && !editor.get_write_confirm_open(),
        "delete-question-window-thread",
        "the question waited on the window thread, or did not wait for the library",
    );
    expect_no_window_thread_work(ctx);
    drop(hold);
    if !ctx.wait_for("the delete question opens", LANDS, || {
        editor.get_write_confirm_open()
    }) {
        return;
    }
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    editor.invoke_write_confirm_accept();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "delete-window-thread",
        "the delete waited for the design library",
    );
    expect_no_window_thread_work(ctx);
    drop(hold);
    ctx.wait_for("the deleted design leaves the list", LANDS, || {
        listed(&ui, row.id).is_none()
    });
    ctx.check_health("delete with the library held");
}

/// A tag added and taken off again while the library is held ends without the tag.
fn two_quick_edits_keep_their_order(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = saved_design(ctx, "held-order") else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    library.invoke_add_tag_to_entry(row.id, "Brief".into());
    library.invoke_remove_tag_from_entry(row.id, "Brief".into());
    library.invoke_add_tag_to_entry(row.id, "Stays".into());
    drop(hold);
    ctx.wait_for("the last tag shows", LANDS, || {
        tags(&ui, row.id) == ["Stays"]
    });
    pump(500);
    let now = tags(&ui, row.id);
    ctx.expect(now == ["Stays"], "edit-order", format!("the tags are {now:?}"));
    ctx.check_health("two quick edits");
}

/// The design that is open follows a tag of its own row: it is marked as changed.
fn the_open_design_follows_an_edit_of_its_row(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = saved_design(ctx, "followed") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        !editor.get_is_dirty(),
        "saved-design",
        "the saved design is marked as changed before the edit",
    ) {
        return;
    }
    ui.global::<LibraryModel>()
        .invoke_add_tag_to_entry(row.id, "Followed".into());
    ctx.wait_for("the open design is marked as changed", LANDS, || {
        editor.get_is_dirty()
    });
    ctx.check_health("the open design follows its row");
}

/// Give the file a real title, a tag that must survive, and an independent PDF payload.
fn open_save_fixture(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let path = ctx.scratch_file(&format!("held-source.{DESIGN_EXTENSION}"));
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let metadata = DesignMetadata {
        id: FILE_ID.to_owned(),
        title: OLD_TITLE.to_owned(),
        tags: vec![OLD_TAG.to_owned()],
        ..DesignMetadata::default()
    };
    let written = design_to_string(&design, None, &DesignExtras {
        metadata: Some(&metadata),
        attachments: &[fixture_pdf()],
        ..DesignExtras::default()
    }).map_err(|error| error.to_string())
      .and_then(|text| fs::write(&path, text).map_err(|error| error.to_string()));
    if !ctx.expect(written.is_ok(), "held-source-file", format!("{written:?}")) {
        return false;
    }
    let prior = harness_support::opened_designs().len();
    harness_support::queue_picker_path(path.clone());
    ui.global::<EditorModel>().invoke_open_native();
    ctx.wait_for("the exact held-save fixture opens", LANDS, || {
        harness_support::opened_designs().get(prior)
            .is_some_and(|opened| Path::new(opened) == path.as_path())
    })
}

/// Select the new local row by its Save As key and require both real stored files.
fn select_held_save_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<DiagramItem> {
    let library = ui.global::<LibraryModel>();
    let url = format!("local://{ROW_ASC}");
    let find = || library.get_diagram_list().iter()
        .find(|row| row.is_local && row.row_url.as_str() == url);
    library.invoke_filters_changed();
    if !ctx.wait_for("the saved fixture is listed under its file key", LANDS, || find().is_some()) {
        return None;
    }
    let row = find()?;
    library.invoke_select_diagram(row.id);
    ctx.wait_for("the saved row's detail and attachments are selected", LANDS, || {
        let detail = library.get_current_detail();
        library.get_selected_entry_id() == row.id
            && detail.id == row.id
            && detail.url == row.row_url
            && !library.get_detail_revision().is_empty()
            && [ROW_ASC, "bench.pdf"].iter().all(|wanted| {
                library.get_current_files().iter().any(|file| file.name.as_str() == *wanted)
            })
    }).then_some(row)
}

fn read_native(path: &Path) -> Result<LoadedDesign, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    design_from_str(&text).map_err(|error| error.to_string())
}

/// Record the independent schedule bytes that the next Save legitimately embeds from the row.
fn saved_row_schedule(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<AttachmentBlob> {
    let path = ctx.scratch_file("held-before-row.asc");
    harness_support::queue_picker_path(path.clone());
    ui.global::<LibraryModel>().invoke_export_asc();
    if !ctx.wait_for("the stored schedule exports", LANDS, || path.is_file()) {
        return None;
    }
    match fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => Some(AttachmentBlob::new(ROW_ASC, AttachmentRole::Asc, bytes)),
        outcome => {
            let cause = outcome.err().map_or_else(|| "the stored ASC was empty".to_owned(), |error| error.to_string());
            ctx.expect(false, "held-original-schedule", cause);
            None
        }
    }
}

fn held_save_baseline(ctx: &mut Ctx<'_>, ui: &MainWindow, row: &DiagramItem, path: &Path)
    -> Option<LoadedDesign>
{
    let before = match read_native(path) {
        Ok(before) => before,
        Err(error) => {
            ctx.expect(false, "read-old-save", error);
            return None;
        }
    };
    let row_tags = tags(ui, row.id);
    let meta = &before.metadata;
    let attachment_names: Vec<_> = before.attachments.iter().map(|file| &file.name).collect();
    let clean = !ui.global::<EditorModel>().get_is_dirty();
    ctx.expect(
        meta.id == FILE_ID && meta.title == OLD_TITLE && row.title.as_str() == OLD_TITLE
            && meta.tags == [OLD_TAG] && row_tags == [OLD_TAG]
            && !meta.planner_excluded && !row.planner_excluded
            && before.attachments == [fixture_pdf()] && clean,
        "before-held-edit",
        format!(
            "file id {:?}, title {:?}, tags {:?}, excluded {}, attachments {attachment_names:?}, clean {clean}; row {} at {:?}, title {:?}, tags {row_tags:?}, excluded {}",
            meta.id, meta.title, meta.tags, meta.planner_excluded, row.id, row.row_url, row.title, row.planner_excluded,
        ),
    ).then_some(before)
}

fn check_held_save_result(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    row: &DiagramItem,
    path: &Path,
    before: &LoadedDesign,
    schedule: AttachmentBlob,
) {
    let editor = ui.global::<EditorModel>();
    let selected = row.id;
    let mut expected_attachments = before.attachments.clone();
    expected_attachments.push(schedule);
    expected_attachments.sort_by(|left, right| left.name.cmp(&right.name));
    let expected_tags = [OLD_TAG, HELD_TAG];
    let saved = ctx.wait_for("the same Save writes the rename and marks and leaves the design clean", LANDS, || {
        !editor.get_is_dirty()
            && listed(ui, selected).is_some_and(|saved_row| {
                saved_row.row_url == row.row_url
                    && saved_row.title == NEW_TITLE
                    && saved_row.planner_excluded
                    && tags(ui, selected) == expected_tags
            })
            && read_native(path).is_ok_and(|written| {
                written.metadata.title == NEW_TITLE
                    && written.metadata.id == before.metadata.id
                    && written.metadata.planner_excluded
                    && written.metadata.tags == expected_tags
                    && written.attachments == expected_attachments
                    && written.design.tiers.len() == before.design.tiers.len() + 1
            })
    });
    if !saved {
        let current_row = listed(ui, selected).map(|listed_row| {
            (listed_row.id, listed_row.title, tags(ui, selected), listed_row.planner_excluded)
        });
        let file = read_native(path).map(|written| {
            let names: Vec<_> = written.attachments.iter().map(|file| file.name.clone()).collect();
            (written.metadata.title, written.metadata.id, written.metadata.tags,
             written.metadata.planner_excluded, written.design.tiers.len(), names,
             written.attachments == expected_attachments)
        });
        ctx.expect(false, "held-save-result", format!("dirty {}; row {current_row:?}; file {file:?}", editor.get_is_dirty()));
    }
}

fn library_return_button(ctx: &Ctx<'_>) -> bool {
    let view = ctx.app.main_view();
    let control = Control::starting("Back to ")
        .role(AccessibleRole::Button)
        .inside_component("LibraryTiersView");
    control.find_all(&view).iter().any(|button| {
        driving::center(ctx.app.ui().window(), button, view.size).is_some()
    })
}

fn press_library_row(ctx: &mut Ctx<'_>, index: usize) -> Option<i32> {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if library.get_panel_collapsed() {
        let credit = match driving::press(ctx.app, Control::named("Show the Library List")) {
            Ok(credit) => credit,
            Err(why) => {
                ctx.expect(false, "held-view-library-press", why);
                return None;
            }
        };
        let open = ctx.wait_for("the library list opens", LANDS, || !library.get_panel_collapsed());
        credit.judge(open);
        if !open {
            return None;
        }
    }
    let row = library.get_diagram_list().row_data(index)?;
    let control = Control::starting(row.title.as_str()).role(AccessibleRole::ListItem);
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "held-view-row-press", why);
            return None;
        }
    };
    let requested = reach("the pressed library row is requested", LANDS, || {
        library.get_requested_entry_id() == row.id
    });
    credit.drives("LibraryModel.select_diagram").judge(requested.is_ok());
    if let Err(why) = requested {
        ctx.expect(false, "held-view-row-select", why);
        return None;
    }
    Some(row.id)
}

fn no_edit_from_a_view_without_an_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    const REFUSED: &str =
        "The design could not be opened: the worker thread could not be created (refused by the UI harness).";
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let fault = harness_support::refuse_next_thread("load-selected-read");
    let Some(id) = press_library_row(ctx, 0) else {
        return ctx.expect(false, "view-only-row", "the library has no first design");
    };
    if !ctx.wait_for("the library reports why the first design could not open", LANDS, || {
        fault.reached()
            && library.get_selected_entry_id() == id
            && viewport.get_view_owner() == 2
            && viewport.get_view_only_reason() == 3
            && viewport.get_view_only_text() == REFUSED
            && !editor.get_has_design()
    }) {
        return false;
    }
    drop(fault);
    let no_return = !library_return_button(ctx);
    let refused = duplicate_first_tier(ctx.app);
    ctx.expect(
        no_return
            && refused.as_ref().is_err_and(|why| {
                why.starts_with("the Library picture cannot return to an editable design;")
            })
            && !editor.get_has_design()
            && harness_support::editor_source_entry_id().is_none()
            && library.get_selected_entry_id() == id,
        "edit-requires-a-design-to-return-to",
        format!("the view without an editor has no Back to control: {no_return}; edit {refused:?}"),
    )
}

fn open_dirty_template_for_held_view(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    if (ctx.app.ui().get_active_tab() != 0 && !select_top_tab(ctx, 0))
        || !template_design(ctx, Card::First)
    {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let ready = reach("the new template owns the visible Design editor", LANDS, || {
        ui.get_active_tab() == 0
            && viewport.get_view_owner() == 1
            && viewport.get_view_only_reason() == 0
            && editor.get_has_design()
            && !ui.get_question_open()
            && !Control::component("EditorView").find_all(&ctx.app.main_view()).is_empty()
            && harness_support::editor_source_entry_id().is_none()
    });
    if let Err(why) = ready {
        ctx.expect(false, "held-view-template", why);
        return None;
    }
    let before = harness_design_revision();
    let count = tier_count(&ui);
    let probe = "manual-paths-probe";
    let probe_already_started = ctx.app.view_worker_roles().contains(&probe);
    let edit = duplicate_first_tier(ctx.app);
    let roles = ctx.app.view_worker_roles();
    let menu_closed = Control::named("Tier Actions")
        .role(AccessibleRole::List)
        .find_all(&ctx.app.main_view())
        .is_empty();
    ctx.expect(
        !probe_already_started && roles.contains(&probe) && menu_closed,
        "held-view-merge-probe-belongs-to-window",
        format!("the real tier menu opened its first merge probe and closed: {menu_closed}; window workers {roles:?}"),
    );
    let changed = before.zip(harness_design_revision()).is_some_and(|(before, after)| {
        before.0 == after.0 && before.1.checked_add(1) == Some(after.1)
    });
    let dirty = ctx.expect(
        edit.is_ok() && changed && count.checked_add(1) == Some(tier_count(&ui))
            && editor.get_is_dirty(),
        "held-view-dirty",
        format!("the visible template takes one real unsaved tier edit: {edit:?}"),
    );
    dirty.then(|| ui.clone_strong())
}

fn an_edit_returns_from_a_held_library_view_only_with_a_design_to_return_to(ctx: &mut Ctx<'_>) {
    let seeds = library_designs();
    if !ctx.relaunch_with_library(&seeds) {
        return;
    }
    {
        let refusal_ui = ctx.app.ui().clone_strong();
        if !no_edit_from_a_view_without_an_editor(ctx, &refusal_ui) {
            return;
        }
    }
    // A view with no editor cannot open its Design commands. Start the held-view route with
    // a fresh window and real library, after the refusal window's handles have gone away.
    if !ctx.relaunch_with_library(&seeds) {
        return;
    }
    if edit_after_returning_from_library(ctx) {
        ctx.app.shutdown();
        ctx.expect(
            ctx.app.view_workers_drained(),
            "held-view-merge-probe-drains-on-close",
            "the closing window did not drain its registered workers",
        );
    }
}

fn edit_after_returning_from_library(ctx: &mut Ctx<'_>) -> bool {
    let Some(ui) = open_dirty_template_for_held_view(ctx) else {
        return false;
    };
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let library = ui.global::<LibraryModel>();
    let revision = harness_design_revision();
    let count = tier_count(&ui);
    let Some(id) = press_library_row(ctx, 1) else {
        return ctx.expect(false, "held-view-row", "the library has no second design");
    };
    let held = reach("the second row holds the picture over the edited design", LANDS, || {
        ui.get_active_tab() == 0
            && viewport.get_view_owner() == 2
            && viewport.get_view_only_reason() == 1
            && library.get_selected_entry_id() == id
            && editor.get_is_dirty()
            && library_return_button(ctx)
    });
    if let Err(why) = held {
        return ctx.expect(false, "held-view-back", why);
    }
    if !ctx.expect(
        revision.is_some() && harness_design_revision() == revision && count > 0
            && harness_support::editor_source_entry_id().is_none(),
        "held-view-has-a-real-back",
        "the view-only row does not offer a real return to the same edited design",
    ) {
        return false;
    }
    let duplicated = duplicate_first_tier(ctx.app);
    let same_design = revision.zip(harness_design_revision()).is_some_and(|(before, after)| {
        before.0 == after.0 && before.1.checked_add(1) == Some(after.1)
    });
    let returned = ctx.expect(
        duplicated.is_ok()
            && same_design
            && viewport.get_view_owner() == 1
            && viewport.get_view_only_reason() == 0
            && ui.get_active_tab() == 0
            && library.get_selected_entry_id() == id
            && listed(&ui, id).is_some()
            && harness_support::editor_source_entry_id().is_none()
            && count.checked_add(1) == Some(tier_count(&ui))
            && editor.get_is_dirty()
            && !library_return_button(ctx),
        "held-view-return-enables-that-designs-tier-action",
        format!("duplicate {duplicated:?}; same edited design {same_design}; view owner {}, reason {}",
                viewport.get_view_owner(), viewport.get_view_only_reason()),
    );
    ctx.check_health("editing after returning from a held library view") && returned
}

/// A rename and two marks asked for while Save prepares are included in that one write.
fn a_library_edit_during_a_save_reaches_the_file(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    if !open_save_fixture(ctx, &ui) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("{SAVE_STEM}.{DESIGN_EXTENSION}")) else {
        return;
    };
    let Some(row) = select_held_save_row(ctx, &ui) else {
        return;
    };
    let Some(before) = held_save_baseline(ctx, &ui, &row, &path) else {
        return;
    };
    let Some(schedule) = saved_row_schedule(ctx, &ui) else {
        return;
    };
    let own_row = Some(i64::from(row.id));
    if !ctx.expect(
        harness_support::editor_source_entry_id() == own_row,
        "held-save-own-row",
        "the selected saved row must already belong to the open design",
    ) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        editor.get_is_dirty()
            && viewport.get_view_owner() == 1
            && viewport.get_view_only_reason() == 0
            && harness_support::editor_source_entry_id() == own_row
            && !library_return_button(ctx),
        "held-save-dirty",
        "the own row must leave the saved design editable so duplicating the tier dirties it",
    ) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let selected = row.id;
    let preparations = harness_support::save_preparation_threads().len();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let mark = harness_support::message_mark();
    editor.invoke_save_native();
    if !ctx.wait_for("the Save preparation reaches its vault read", LANDS, || {
        harness_support::save_preparation_threads().len() == preparations + 1
    }) {
        return;
    }
    library.invoke_toggle_planner_excluded(selected);
    library.invoke_add_tag_to_entry(selected, HELD_TAG.into());
    library.invoke_rename_diagram(selected, NEW_TITLE.into());
    let responsive = event_loop_marker(ctx) && hold.still_held();
    let unpublished = read_native(&path).is_ok_and(|written| {
        written.metadata.title == OLD_TITLE && written.metadata.tags == [OLD_TAG]
            && !written.metadata.planner_excluded
            && written.design.tiers.len() == before.design.tiers.len()
            && written.attachments == before.attachments
    });
    drop(hold);
    ctx.expect(
        responsive && unpublished,
        "edits-queued",
        format!("responsive under the hold {responsive}; file still at the original edit {unpublished}"),
    );
    check_held_save_result(ctx, &ui, &row, &path, &before, schedule);
    let warnings: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| matches!(message.kind.as_str(), "warning" | "error"))
        .map(|message| message.text)
        .collect();
    ctx.expect(warnings.is_empty(), "save-warnings", format!("{warnings:?}"));
    ctx.check_health("a library edit during a Save");
}
