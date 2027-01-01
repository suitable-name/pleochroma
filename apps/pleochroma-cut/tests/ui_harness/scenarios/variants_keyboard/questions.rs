//! The menu of a variant for a screen reader, the delete question and the text comparison in the
//! wired window.

use super::{
    FEW, SETTLE, focused_card, open_variants_view, save_variants, stroke, tab_to_card, tab_until,
};
use crate::support::{Ctx, HarnessApp, app::{pump, wait_until}, driving};
use pleochroma_cut::{
    EditorModel, MainWindow, PreferencesModel, VariantDiffRow, VariantsModel,
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, Model, ModelRc, VecModel,
    platform::Key,
    private_unstable_api::re_exports::WindowInner,
};
use uiprobe::AccessibleRole;

/// The accessible action of "Rename" in an open menu closes the menu, opens the form and leaves
/// the keyboard in the name field.
pub(super) fn rename_by_screen_reader(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    variants: &VariantsModel<'_>,
) {
    variants.set_menu_entry(pleochroma_cut::VariantRowData::default());
    let menu = tab_until(ctx.app, ui, Key::Space, || {
        !variants.get_menu_entry().key.is_empty()
    });
    if !ctx.expect(menu, "variants-menu-again", "the menu never opened") {
        return;
    }
    let wanted = format!("Rename {}", variants.get_menu_entry().name);
    let entry = ctx
        .app
        .main_view()
        .by_label(&wanted)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
    let Some(entry) = entry else {
        ctx.expect(false, "variants-menu-entry", format!("no entry {wanted:?}"));
        return;
    };
    entry.invoke_accessible_default_action();
    pump(200);
    let popups = WindowInner::from_pub(ui.window()).active_popups().len();
    ctx.expect(
        variants.get_form_mode() == 2 && popups == 0,
        "variants-menu-closed",
        format!("form mode {}, {popups} popups", variants.get_form_mode()),
    );
    stroke(ui.window(), "z");
    ctx.expect(
        variants.get_form_name().contains('z'),
        "variants-menu-field",
        format!("the name reads {:?}", variants.get_form_name()),
    );
    variants.invoke_cancel_form();
    pump(100);
}


/// Enter on the delete question cancels it; only "Delete" deletes.
pub(super) fn wired_delete_question(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_variants_view(ctx)
        || !ctx.expect(
            save_variants(&ui, FEW),
            "variants-saved",
            "the variants were not saved",
        )
    {
        return;
    }
    let variants = ui.global::<VariantsModel>();
    let (Some(second), Some(next)) = (variants.get_rows().row_data(1), variants.get_rows().row_data(2)) else {
        ctx.expect(false, "variants-second-card", "the intended card and its successor are missing");
        return;
    };
    let focused = tab_to_card(ctx.app, &ui, &second.key);
    if !ctx.expect(focused, "variants-second-card", format!("Tab never reached {}", second.name)) {
        return;
    }
    let before = harness_support::editor_design_dump();
    stroke(ui.window(), Key::Delete);
    pump(200);
    stroke(ui.window(), Key::Return);
    ctx.wait_for("the variants come to rest after the cancel", SETTLE, || {
        !variants.get_busy()
    });
    pump(200);
    ctx.expect(
        harness_support::editor_design_dump() == before && variants.get_rows().row_count() == FEW,
        "variants-question-cancel",
        "Enter on the question changed the design or the list",
    );
    ctx.expect(
        focused_card(ctx.app).as_ref() == Some(&second.key),
        "variants-question-keyboard",
        format!("the keyboard is on {:?}, expected {}", focused_card(ctx.app), second.key),
    );
    stroke(ui.window(), Key::Delete);
    pump(200);
    stroke(ui.window(), Key::Backtab);
    stroke(ui.window(), Key::Return);
    let deleted = wait_until(SETTLE, || {
        !variants.get_busy() && variants.get_rows().row_count() == FEW - 1
            && variants.get_rows().iter().all(|row| row.key != second.key)
    });
    pump(300);
    ctx.expect(deleted, "variants-question-delete", "nothing was deleted");
    ctx.expect(
        focused_card(ctx.app).as_ref() == Some(&next.key),
        "variants-delete-keyboard",
        format!("the keyboard is on {:?}, expected {}", focused_card(ctx.app), next.key),
    );
    ctx.check_health("delete question by keyboard");
}

/// Escape leaves the text comparison without reaching the window, and its columns line up.
pub(super) fn comparison_keeps_the_tier(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(false);
    if !open_variants_view(ctx)
        || !ctx.expect(
            save_variants(&ui, 2),
            "variants-saved",
            "the variants were not saved",
        )
    {
        return;
    }
    ui.global::<EditorModel>().set_selected_tier_index(0);
    pump(200);
    let control = Control::named("Compare Text").inside_component("VariantsCompareCard");
    if let Err(why) = driving::scroll_to(ctx.app, "VariantsSection", control) {
        ctx.expect(false, "variants-compare-button", why);
        return;
    }
    let view = ctx.app.main_view();
    let scroll = Control::element("VariantsSection::variants-scroll");
    let visible = scroll.find_all(&view).iter().any(|area| {
        let origin = area.absolute_position();
        let size = area.size();
        control.find_all(&view).iter().any(|button| {
            view.spot(button).click_point().is_some_and(|(x, y)| {
                (origin.x..origin.x + size.width).contains(&x)
                    && (origin.y..origin.y + size.height).contains(&y)
            })
        })
    });
    if !ctx.expect(visible, "variants-compare-button", "Compare Text is clipped by the Variants scroller") {
        return;
    }
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit.drives("VariantsModel.compare_text"),
        Err(why) => {
            ctx.expect(false, "variants-compare-button", why);
            return;
        }
    };
    let variants = ui.global::<VariantsModel>();
    let open = ctx.wait_for("the text comparison arrives", SETTLE, || {
        variants.get_diff_open() && !variants.get_diff_busy()
    });
    credit.judge(open);
    if !open {
        return;
    }
    columns_have_one_width(ctx, &variants);
    stroke(ui.window(), Key::Escape);
    pump(200);
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    ctx.expect(
        !variants.get_diff_open() && selected == 0,
        "variants-compare-escape",
        format!(
            "comparison open {}, selected tier {selected}",
            variants.get_diff_open()
        ),
    );
    ctx.check_health("Escape in the text comparison");
}

/// The number columns leave the agreed width for text, and long tokens wrap within that width.
fn columns_have_one_width(ctx: &mut Ctx<'_>, variants: &VariantsModel<'_>) {
    ctx.app.set_size(1280, 1024);
    let texts = ["Short line".to_owned(), "i".repeat(400), "W".repeat(400)];
    let rows: Vec<VariantDiffRow> = texts
        .iter()
        .map(|text| VariantDiffRow {
            kind: 0,
            old_line: "1".into(),
            new_line: "2".into(),
            text: text.as_str().into(),
        })
        .collect();
    variants.set_diff_rows(ModelRc::new(VecModel::from(rows)));
    pump(50);
    let rows = texts.each_ref().map(|text| reveal_diff_row(ctx.app, text));
    ctx.expect(
        matches!(rows.as_slice(), [Ok(short), Ok(narrow), Ok(wide)] if
            short.text_fits && narrow.text_fits && wide.text_fits
                && close_to(short.height, 18.0)
                && narrow.height > short.height && wide.height > narrow.height
                && close_to(short.text_width, narrow.text_width)
                && close_to(narrow.text_width, wide.text_width)),
        "variants-compare-columns",
        format!("the comparison rows are {rows:?}"),
    );
}

fn reveal_diff_row(app: &HarnessApp, label: &str) -> Result<DiffRowLayout, String> {
    let view = app.main_view();
    let list = view.root.query_descendants().match_inherits("VariantDiffPage").find_first()
        .and_then(|page| page.query_descendants().match_inherits("ListView").find_first())
        .ok_or("the comparison has no mounted text list")?;
    list.scroll(0.0, 600.0);
    pump(100);
    // The row may already exist as a delegate while its last lines are still below the clip.
    for _ in 0..12 {
        if let Some(row) = diff_row_layout(&app.main_view(), label).filter(DiffRowLayout::revealed) {
            return Ok(row);
        }
        list.scroll(0.0, -24.0);
        pump(50);
    }
    let row = diff_row_layout(&app.main_view(), label);
    if let Some(revealed) = row.filter(DiffRowLayout::revealed) {
        return Ok(revealed);
    }
    Err(format!("the {}-character row is clipped in list {:?}; layout {row:?}", label.len(), list.size()))
}

#[derive(Clone, Copy, Debug)]
struct DiffRowLayout {
    height: f32,
    text_width: f32,
    text_height: f32,
    visible: Option<(f32, f32)>,
    text_fits: bool,
}

impl DiffRowLayout {
    fn revealed(&self) -> bool {
        self.visible.is_some_and(|(width, height)| {
            close_to(width, self.text_width) && close_to(height, self.text_height)
        })
    }
}

fn diff_row_layout(view: &uiprobe::view::WindowView, label: &str) -> Option<DiffRowLayout> {
    let row = view.root.query_descendants().match_accessible_role(AccessibleRole::ListItem)
        .match_accessible_label(label).find_first()?;
    let texts = row.query_descendants().match_inherits("Text").find_all();
    let [old, new, text] = texts.as_slice() else {
        return None;
    };
    let size = row.size();
    let visible = view.spot(text).visible_rect().map(|rect| (rect.w, rect.h));
    let text_size = text.size();
    let text_origin = text.absolute_position();
    let new_origin = new.absolute_position();
    let text_fits = close_to(old.size().width, 36.0) && close_to(new.size().width, 36.0)
        && old.absolute_position().x + old.size().width < new_origin.x
        && new_origin.x + new.size().width < text_origin.x
        && close_to(text_size.width, (size.width - 119.0).max(40.0))
        && text_origin.x + text_size.width <= row.absolute_position().x + size.width + 0.5
        && text_size.height <= size.height + 0.5;
    Some(DiffRowLayout {
        height: size.height,
        text_width: text_size.width,
        text_height: text_size.height,
        visible,
        text_fits,
    })
}

fn close_to(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.5
}
