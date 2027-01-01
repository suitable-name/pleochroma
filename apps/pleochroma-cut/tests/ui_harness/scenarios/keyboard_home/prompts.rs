//! Scenarios of the library's prompts and card menu in the wired window: what is typed reaches
//! the library, and the window's shortcuts work at once.

use super::{
    super::{
        Scenario,
        dialogs::{edit_design, press_last_or_report},
        editor::{Card, show_edit_tab, template_design},
        existing_install,
    },
    controls,
};
use crate::support::{
    Ctx, app::{pump, wait_until}, driving::{field_text, pointer_press, press, type_text}, effects::Credit,
    library_designs,
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, KeyboardHolder, LibraryModel, MainWindow, ViewportModel,
    harness_routes::control::Control,
    harness_support::{self, editor_design_dump, keyboard_holder},
};
use slint::{ComponentHandle, Model, private_unstable_api::re_exports::WindowInner};
use std::time::Duration;
use uiprobe::AccessibleRole;

const WAIT: Duration = Duration::from_secs(30);

/// The scenarios of this file and the shared-control ones that have no room in the parent.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tab_stays_in_the_unsaved_changes_question",
            seed: existing_install,
            run: tab_stays_in_the_unsaved_changes_question,
        },
        Scenario {
            name: "a_control_without_a_hint_opens_no_tooltip",
            seed: existing_install,
            run: controls::a_control_without_a_hint_opens_no_tooltip,
        },
        Scenario {
            name: "an_inline_name_field_commits_once",
            seed: existing_install,
            run: controls::an_inline_name_field_commits_once,
        },
        Scenario {
            name: "a_typed_tag_survives_the_list",
            seed: existing_install,
            run: a_typed_tag_survives_the_list,
        },
        Scenario {
            name: "a_title_typed_for_one_design_never_reaches_another",
            seed: existing_install,
            run: a_title_typed_for_one_design_never_reaches_another,
        },
        Scenario {
            name: "the_shape_list_gives_the_keyboard_back_in_the_window",
            seed: existing_install,
            run: the_shape_list_gives_the_keyboard_back_in_the_window,
        },
        Scenario {
            name: "the_card_menu_closes_in_the_window",
            seed: existing_install,
            run: the_card_menu_closes_in_the_window,
        },
        Scenario {
            name: "the_card_menu_opens_the_delete_question",
            seed: existing_install,
            run: the_card_menu_opens_the_delete_question,
        },
    ]
}

/// Tab, Backtab and Shift+Tab stay in the real "Unsaved Changes" question, and Escape cancels
/// it without touching the design.
fn tab_stays_in_the_unsaved_changes_question(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let before = editor_design_dump();
    editor.invoke_open_native();
    pump(150);
    if !ctx.expect(
        editor.get_unsaved_dialog_open(),
        "unsaved-question-opens",
        "Opening another design should ask about changes.",
    ) {
        return;
    }
    for key in ["Tab", "Backtab", "Shift+Tab"] {
        for press in 0..12 {
            ctx.press(key);
            pump(0);
            let path = harness_support::focus_path(ui.window());
            if !ctx.expect(
                path.iter().any(|name| name.as_str() == "ConfirmActionDialog"),
                "tab-stays-in-question",
                format!("{key} {press}: the focus is {path:?}"),
            ) {
                break;
            }
        }
    }
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !editor.get_unsaved_dialog_open() && editor_design_dump() == before,
        "question-escapes",
        "Escape did not cancel the question, or the design changed.",
    );
}

/// The seeded library in a large window; `false` after a finding.
fn seeded(ctx: &mut Ctx<'_>) -> bool {
    if !ctx.relaunch_with_library(&library_designs()) {
        return false;
    }
    ctx.app.set_size(2560, 1440);
    pump(300);
    true
}

/// Id and title of list row `row`.
fn listed(ctx: &Ctx<'_>, row: usize) -> Option<(i32, String)> {
    let item = ctx.app.ui().global::<LibraryModel>().get_diagram_list().row_data(row)?;
    Some((item.id, item.title.to_string()))
}

fn title_of(library: &LibraryModel<'_>, id: i32) -> Option<String> {
    library
        .get_diagram_list()
        .iter()
        .find(|row| row.id == id)
        .map(|row| row.title.to_string())
}

/// Selects the design and waits for its detail.
fn open_detail(ctx: &mut Ctx<'_>, id: i32) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    library.invoke_select_diagram(id);
    ctx.wait_for("the detail of the design is shown", WAIT, || {
        library.get_current_detail().id == id && library.get_selected_entry_id() == id
    })
}

fn popups(ctx: &Ctx<'_>) -> usize {
    WindowInner::from_pub(ctx.app.ui().window())
        .active_popups()
        .len()
}

/// Presses `label` and lets the window settle; a button that is not there is the finding
/// `check`.
fn click(ctx: &mut Ctx<'_>, label: &str, check: &str) -> Option<Credit> {
    let clicked = press_last_or_report(ctx, &[label], check);
    pump(300);
    clicked
}

fn expect_palette(ctx: &mut Ctx<'_>, after: &str) {
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    ctx.press("Ctrl+K");
    pump(300);
    ctx.expect(
        palette.get_open(),
        "shortcut-after-prompt",
        format!("{after}: Ctrl+K opened nothing"),
    );
    ctx.press("Escape");
    pump(300);
}

fn a_typed_tag_survives_the_list(ctx: &mut Ctx<'_>) {
    if !seeded(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some((id, title)) = listed(ctx, 0) else {
        ctx.expect(false, "library-titles", "the library is empty");
        return;
    };
    if !open_detail(ctx, id) {
        return;
    }
    let Some(menu) = click(ctx, &format!("More Actions for {title}"), "tag-prompt") else {
        return;
    };
    let Some(add) = click(ctx, "Add Tag", "tag-prompt") else {
        menu.failed();
        return;
    };
    for ch in ["o", "p", "a", "l"] {
        ctx.press(ch);
    }
    // Folding the list takes the field away without a key.
    let Some(fold) = click(ctx, "Hide the Library List", "library-fold") else {
        menu.failed();
        add.failed();
        return;
    };
    let tagged = ctx.wait_for("the typed tag reaches the design", WAIT, || {
        library.get_diagram_list().iter().any(|row| {
            row.id == id && row.tags.iter().any(|tag| tag.as_str() == "opal")
        })
    });
    menu.judge(tagged);
    add.judge(tagged);
    fold.judge(tagged);
}

fn a_title_typed_for_one_design_never_reaches_another(ctx: &mut Ctx<'_>) {
    if !seeded(ctx) {
        return;
    }
    // A real unsaved editor design keeps library rows view-only, with their full header and pencil.
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let (Some((first, first_title)), Some((second, second_title))) = (listed(ctx, 0), listed(ctx, 1)) else {
        ctx.expect(false, "library-titles", "the library needs two designs");
        return;
    };
    if !ctx.expect(first != second && first_title != second_title, "library-titles", "the two source rows must be distinct") {
        return;
    }
    library.invoke_select_diagram(first);
    if !wait_for_rename_detail(ctx, &ui, first, &first_title) {
        return;
    }
    let Some(rename) = type_rename(ctx, &ui, first, &first_title, "Redone") else {
        return;
    };
    if !ctx.expect(
        title_of(&library, first).as_deref() == Some(first_title.as_str())
            && title_of(&library, second).as_deref() == Some(second_title.as_str()),
        "rename-draft-not-written",
        "a title changed before the library selection moved",
    ) {
        rename.failed();
        return;
    }
    library.invoke_select_diagram(second);
    let changed = ctx.wait_for("the first design gets the draft after changing rows", WAIT, || {
        library.get_renaming_id() < 0 && title_of(&library, first).as_deref() == Some("Redone")
    });
    let second_shown = wait_for_rename_detail(ctx, &ui, second, &second_title);
    let kept = title_of(&library, second);
    let only_first = ctx.expect(
        kept.as_deref() == Some(second_title.as_str()),
        "title-reached-another",
        format!("the second design is called {kept:?}"),
    );
    rename.judge(changed && second_shown && only_first);
    if !changed || !second_shown || !only_first {
        return;
    }

    // Return stores the second title and gives the window its shortcuts back.
    let Some(rename) = type_rename(ctx, &ui, second, &second_title, "Two") else {
        return;
    };
    ctx.press("Return");
    let returned = ctx.wait_for("Return stores only the second title", WAIT, || {
        library.get_renaming_id() < 0
            && library.get_current_detail().id == second
            && library.get_current_detail().title == "Two"
            && title_of(&library, second).as_deref() == Some("Two")
            && title_of(&library, first).as_deref() == Some("Redone")
    });
    rename.judge(returned);
    if returned {
        rename_header_buttons(ctx, &ui, first, second);
    }
    expect_palette(ctx, "a rename");
}

/// Saves and cancels typed titles through both dedicated header buttons on the second row.
fn rename_header_buttons(ctx: &mut Ctx<'_>, ui: &MainWindow, other: i32, target: i32) {
    let library = ui.global::<LibraryModel>();
    for (old, draft, label, wanted) in [
        ("Two", "Renamed in the Header", "Save the New Title", "Renamed in the Header"),
        ("Renamed in the Header", "Discard this draft", "Cancel the Rename", "Renamed in the Header"),
    ] {
        let Some(pencil) = type_rename(ctx, ui, target, old, draft) else {
            return;
        };
        let unchanged = title_of(&library, target).as_deref() == Some(old);
        pencil.judge(ctx.expect(unchanged, "title-before-button", "typing wrote the title before the header button was pressed"));
        if !unchanged {
            return;
        }
        let control = Control::named(label).inside_component("DetailHeaderView");
        let press = match press(ctx.app, control) {
            Ok(press) => press,
            Err(why) => {
                ctx.expect(false, "rename-header-button", why);
                return;
            }
        };
        let kept = ctx.wait_for(label, WAIT, || {
            library.get_renaming_id() < 0
                && library.get_selected_entry_id() == target
                && library.get_current_detail().id == target
                && library.get_current_detail().title.as_str() == wanted
                && title_of(&library, target).as_deref() == Some(wanted)
                && title_of(&library, other).as_deref() == Some("Redone")
        });
        press.judge(kept);
        if !kept {
            return;
        }
    }
}

fn wait_for_rename_detail(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32, title: &str) -> bool {
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    ctx.wait_for("the named library design settles in the full header", WAIT, || {
        library.get_selected_entry_id() == id
            && library.get_requested_entry_id() == id
            && library.get_current_detail().id == id
            && library.get_current_detail().title == title
            && library.get_detail_geometry_ready()
            && library.get_edit_reason().is_empty()
            && viewport.get_view_owner() == 2
            && viewport.get_view_only()
            && editor.get_is_dirty()
    })
}

/// Types an exact replacement into the selected row's live rename field.
fn type_rename(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32, old: &str, new: &str) -> Option<Credit> {
    let library = ui.global::<LibraryModel>();
    let pencil = Control::named("Rename This Design")
        .role(AccessibleRole::Button)
        .inside_component("DetailHeaderView");
    let field = Control::named("Design Title")
        .role(AccessibleRole::TextInput)
        .inside_component("DetailHeaderView");
    let credit = match pointer_press(ctx.app, pencil) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "rename-pencil", why);
            return None;
        }
    };
    let app = &*ctx.app;
    let focused = crate::support::reach("the live title field belongs to the chosen row", WAIT, || {
        library.get_renaming_id() == id && library.get_rename_text() == old
            && field_text(app, field).as_deref() == Some(old)
            && field.find_all(&app.main_view()).iter().any(|entry| harness_support::focus_is_in(ui.window(), entry))
    });
    if !ctx.expect(
        focused.is_ok(),
        "rename-draft-belongs-to-the-row",
        format!("row {}, draft {:?}, expected {id} {old:?}, focus {focused:?}",
            library.get_renaming_id(), library.get_rename_text()),
    ) {
        credit.failed();
        return None;
    }
    ctx.press("Ctrl+A");
    type_text(ui.window(), new);
    let typed = ctx.expect(
        library.get_renaming_id() == id
            && library.get_rename_text() == new && field_text(ctx.app, field).as_deref() == Some(new),
        "rename-draft-replaced",
        format!("row {}, typed {:?}, expected {id} {new:?}",
            library.get_renaming_id(), library.get_rename_text()),
    );
    if typed {
        Some(credit)
    } else {
        credit.failed();
        None
    }
}

fn the_shape_list_gives_the_keyboard_back_in_the_window(ctx: &mut Ctx<'_>) {
    if !seeded(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some(local) = library.get_diagram_list().iter().find(|row| row.is_local) else {
        ctx.expect(false, "library-local", "no design of the cutter's own is listed");
        return;
    };
    if !open_detail(ctx, local.id) {
        return;
    }
    let before = library.get_current_detail().shape;
    let Some(correct) = click(ctx, "Correct the Shape", "shape-button") else {
        return;
    };
    let cancel = Control::named("Cancel the Shape Change").inside_component("DesignChipsRow");
    let cancelled = match press(ctx.app, cancel) {
        Ok(cancelled) => cancelled,
        Err(why) => {
            correct.failed();
            ctx.expect(false, "shape-cancel-button", why);
            return;
        }
    };
    let kept = {
        let app = &*ctx.app;
        wait_until(WAIT, || {
            library.get_selected_entry_id() == local.id
                && library.get_current_detail().id == local.id
                && library.get_current_detail().shape == before
                && cancel.find_all(&app.main_view()).is_empty()
                && app.main_view().has("Correct the Shape")
        })
    };
    correct.judge(kept);
    cancelled.judge(ctx.expect(kept, "shape-cancel-button", "Cancel did not close the editor and retain the shape of the selected design"));
    if !kept {
        return;
    }
    let Some(correct) = click(ctx, "Correct the Shape", "shape-button") else {
        return;
    };
    ctx.press("Down");
    correct.judge(ctx.wait_for("the picked shape is stored", WAIT, || {
        let shape = library.get_current_detail().shape;
        !shape.is_empty() && shape != before
    }));
    pump(500);
    ctx.expect(
        keyboard_holder(ui.window()) == KeyboardHolder::Control,
        "keyboard-after-shape",
        "nothing has the keyboard after the pick",
    );
    expect_palette(ctx, "a shape pick");
}

fn the_card_menu_closes_in_the_window(ctx: &mut Ctx<'_>) {
    if !seeded(ctx) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some((id, title)) = listed(ctx, 0) else {
        ctx.expect(false, "library-titles", "the library is empty");
        return;
    };
    ui.global::<LibraryModel>().set_cursor_id(id);
    editor.set_selected_tier_index(1);
    pump(300);
    let Some(menu) = click(ctx, &format!("More Actions for {title}"), "card-menu") else {
        return;
    };
    let open = popups(ctx) == 1;
    menu.judge(ctx.expect(open, "card-menu", "the menu did not open"));
    ctx.press("Escape");
    pump(300);
    let selected = editor.get_selected_tier_index();
    ctx.expect(
        popups(ctx) == 0 && selected == 1,
        "card-menu-escape",
        format!("{} popups, tier {selected}", popups(ctx)),
    );
}

fn the_card_menu_opens_the_delete_question(ctx: &mut Ctx<'_>) {
    if !seeded(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let Some((id, title)) = listed(ctx, 0) else {
        ctx.expect(false, "library-titles", "the library is empty");
        return;
    };
    library.set_show_ignored(true);
    library.invoke_toggle_ignored(id);
    let ignored = ctx.wait_for("the design is shown as ignored", WAIT, || {
        library
            .get_diagram_list()
            .iter()
            .any(|row| row.id == id && row.ignored)
    });
    ctx.app.set_size(1400, 480);
    library.set_cursor_id(id);
    pump(300);
    if !ignored {
        return;
    }
    let Some(menu) = click(ctx, &format!("More Actions for {title}"), "card-menu") else {
        return;
    };
    ctx.press("End");
    ctx.press("Return");
    menu.judge(ctx.wait_for("the delete question opens", WAIT, || {
        editor.get_write_confirm_open() && editor.get_write_confirm_heading() == "Delete Design?"
    }));
    ctx.press("Escape");
}
