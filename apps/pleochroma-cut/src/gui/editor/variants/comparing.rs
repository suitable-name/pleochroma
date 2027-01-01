//! The Variants view's two comparisons: two designs side by side in the compare window, or as
//! a text diff on its own page.
//!
//! The buttons that save, rename, delete and open variants are in `actions`, which keeps the
//! helpers both halves share. The same rules hold here: every function runs on the UI thread,
//! the library and the render context are read on a worker and the continuation gets the
//! window's shared state from the job's answer. `VariantsModel.busy` is on from the click until
//! the continuation runs. A comparison changes nothing: a side brings its material along.

use super::{
    Deps, Origin,
    actions::{is_busy, set_busy},
    identity_of,
    jobs::landing,
    material::{prepare, side_material},
    refresh, store,
};
use crate::{
    MainWindow, VariantDiffRow, VariantsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, run_in_background},
        editor::{
            compare::{SideMaterial, VariantSide, open_loaded_compare},
            state::EmbeddedMaterial,
        },
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
        vault_desk,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    guide::solving_events::VARIANTS_COMPARED,
    variants::{
        diff::{self, DiffView},
        origin::comparison_is_stale,
        rows::{self, Choice},
        texts::{
            EDITOR_BUSY_TEXT, NO_DESIGN_TEXT, STALE_COMPARE_TEXT, VARIANT_GONE_TEXT,
            picture_label, side_notes,
        },
    },
};
use pleochroma_vault::model::design_variant::VariantSummary;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    borrow::Cow,
    rc::Rc,
    sync::{Arc, Mutex},
};

// --- comparing ---------------------------------------------------------------------------

/// One of the two designs being compared.
#[derive(Clone)]
struct Side {
    choice: Choice,
    label: String,
}

/// The side for `choice`, or `None` when it names a variant that is not in `list`.
fn side_for(choice: Choice, list: &[VariantSummary]) -> Option<Side> {
    match choice {
        Choice::Current => Some(Side {
            choice,
            label: rows::CURRENT_LABEL.to_owned(),
        }),
        Choice::Variant(id) => {
            list.iter()
                .find(|variant| variant.variant_id == id)
                .map(|variant| Side {
                    choice,
                    label: variant.name.clone(),
                })
        }
    }
}

/// A compared design, the material data it brings that the library lacks, and what its loader
/// set aside (empty for the current design).
type LoadedSide = (Design, Option<CustomMaterialSnapshot>, String);

/// The design `side` stands for, with its material data and the loader's notes.
fn side_design(
    db: &pleochroma_vault::db::sqlite::Database,
    uuid: &str,
    side: &Side,
    current: &Design,
) -> Result<LoadedSide, String> {
    match side.choice {
        Choice::Current => Ok((current.clone(), None, String::new())),
        Choice::Variant(id) => store::load_stored(db, uuid, id)
            .map(|loaded| (loaded.design, loaded.material, loaded.notes))
            .map_err(|problem| format!("\"{}\": {problem}", side.label)),
    }
}

/// Names `design`'s material as the document selects it and, when the side brings a material
/// of its own, adds its gem to `custom` (so a second material of that name gets another
/// name). Returns it, with the sentence for data this build cannot use.
fn own_material(
    design: &mut Design,
    data: Option<CustomMaterialSnapshot>,
    held: &[EmbeddedMaterial],
    custom: &mut Cow<'_, [GemMaterial]>,
) -> (Option<SideMaterial>, Option<String>) {
    let Some(restored) = prepare(design, data, held, custom) else {
        return (None, None);
    };
    let unusable = restored.optics.is_err().then(|| restored.note());
    let own = side_material(design.girdle_diameter_mm, restored);
    if let Some(own) = &own {
        custom.to_mut().push(own.gem.clone());
    }
    (own, unusable)
}

/// The text comparison of two designs, each with the material data it brings and what its
/// loader set aside, and the warning for what was not read.
fn text_view(
    first: (Design, Option<CustomMaterialSnapshot>, &str, &str),
    second: (Design, Option<CustomMaterialSnapshot>, &str, &str),
    held: &[EmbeddedMaterial],
    catalog: &[GemMaterial],
) -> (DiffView, Option<String>) {
    let mut custom = Cow::Borrowed(catalog);
    let (mut before, before_data, before_label, before_notes) = first;
    let (mut after, after_data, after_label, after_notes) = second;
    let mut said = [before_notes.to_owned(), after_notes.to_owned()];
    let sides = [(&mut before, before_data), (&mut after, after_data)];
    for ((design, data), notes) in sides.into_iter().zip(&mut said) {
        if let (_, Some(unusable)) = own_material(design, data, held, &mut custom) {
            notes.push(' ');
            notes.push_str(&unusable);
        }
    }
    let view = diff::compare_designs((&before, before_label), (&after, after_label), &custom);
    let notes = side_notes([(before_label, &said[0]), (after_label, &said[1])]);
    (view, notes)
}

/// How to show the two designs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CompareKind {
    Pictures,
    Text,
}

/// What a comparison worker brings back.
enum Compared {
    Pictures(Box<VariantSide>, Box<VariantSide>),
    Text(DiffView),
}

/// The two compared designs as `kind` shows them, and the warning for what was not read.
fn compared(
    kind: CompareKind,
    (first, second): (Side, Side),
    (before, after): (LoadedSide, LoadedSide),
    held: &[EmbeddedMaterial],
    catalog: &[GemMaterial],
) -> (Compared, Option<String>) {
    if kind == CompareKind::Text {
        let (view, notes) = text_view(
            (before.0, before.1, &first.label, &before.2),
            (after.0, after.1, &second.label, &after.2),
            held,
            catalog,
        );
        return (Compared::Text(view), notes);
    }
    let notes = side_notes([(&first.label, &before.2), (&second.label, &after.2)]);
    let mut custom = Cow::Borrowed(catalog);
    let [before, after] = [(first, before), (second, after)].map(|(side, (mut design, data, _))| {
        match side.choice {
            Choice::Current => VariantSide::open_design(),
            Choice::Variant(_) => {
                let (own, _) = own_material(&mut design, data, held, &mut custom);
                VariantSide::fixed_with(design, picture_label(Some(&side.label)), own)
            }
        }
    });
    (
        Compared::Pictures(Box::new(before), Box::new(after)),
        notes,
    )
}

pub(super) fn compare_pictures(ui: &MainWindow, deps: &Rc<Deps>) {
    compare(ui, deps, CompareKind::Pictures);
}

pub(super) fn compare_text(ui: &MainWindow, deps: &Rc<Deps>) {
    compare(ui, deps, CompareKind::Text);
}

/// What a comparison starts from.
struct CompareStart {
    uuid: String,
    current: Design,
    /// Read on the worker alone, for its catalogue.
    render_ctx: Arc<Mutex<RenderContext>>,
    /// The materials the open document holds itself.
    held: Vec<EmbeddedMaterial>,
}

/// Whether one side of the pair is the design as it stands.
const fn shows_current(first: Choice, second: Choice) -> bool {
    matches!(first, Choice::Current) || matches!(second, Choice::Current)
}

/// What the comparison reads from the editor, or `None` after saying why not. Only a
/// comparison that shows the current design applies the waiting edits: two saved variants do
/// not read the open design.
fn start_of(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    shows_current: bool,
) -> Option<(CompareStart, Origin)> {
    if shows_current && !crate::gui::editor::drain_pending_edits(ui) {
        return None;
    }
    let Some(start) = deps.with_state(|state| {
        identity_of(state).uuid.map(|uuid| CompareStart {
            uuid,
            current: state.design.clone(),
            render_ctx: Arc::clone(&deps.render_ctx),
            held: state.file_extras.embedded_materials().to_vec(),
        })
    }) else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return None;
    };
    let Some(start) = start else {
        show_toast(ui, NO_DESIGN_TEXT, MessageKind::Info);
        return None;
    };
    let Some(origin) = deps.origin() else {
        show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
        return None;
    };
    Some((start, origin))
}

fn compare(ui: &MainWindow, deps: &Rc<Deps>, kind: CompareKind) {
    if is_busy(ui, deps) {
        return;
    }
    let model = ui.global::<VariantsModel>();
    let chosen = rows::resolve_pair(
        &deps.page.borrow().choices,
        model.get_compare_first(),
        model.get_compare_second(),
    );
    let (first, second) = match chosen {
        Ok(pair) => pair,
        Err(sentence) => return show_toast(ui, sentence, MessageKind::Info),
    };
    let sides = {
        let page = deps.page.borrow();
        (side_for(first, &page.list), side_for(second, &page.list))
    };
    let (Some(first), Some(second)) = sides else {
        show_toast(ui, VARIANT_GONE_TEXT, MessageKind::Info);
        return refresh(ui, deps);
    };
    let Some((start, origin)) = start_of(ui, deps, shows_current(first.choice, second.choice))
    else {
        return;
    };
    set_busy(ui, deps, true);
    let token = if kind == CompareKind::Text {
        open_diff_page(ui, deps, &first.label, &second.label)
    } else {
        0
    };
    start_comparison(ui, deps, kind, (token, origin), (first, second), start);
}

/// Starts the worker that loads both designs and, for text, works out the comparison.
fn start_comparison(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    kind: CompareKind,
    (token, origin): (u64, Origin),
    sides: (Side, Side),
    start: CompareStart,
) {
    let shows_current = shows_current(sides.0.choice, sides.1.choice);
    let done = landing(
        deps,
        "The designs could not be compared",
        move |ui: &MainWindow, deps, answer| {
            finish_compare(ui, deps, (&origin, shows_current), token, answer);
        },
    );
    let Some(vault) = vault_desk::vault() else {
        return done(ui, Err(Lost::Closed));
    };
    run_in_background(
        "variant-compare",
        ui,
        move || {
            let CompareStart {
                uuid,
                current,
                render_ctx,
                held,
            } = start;
            let loaded = vault.read(|db| {
                Ok::<_, String>((
                    side_design(db, &uuid, &sides.0, &current)?,
                    side_design(db, &uuid, &sides.1, &current)?,
                ))
            })?;
            let catalog = RenderContext::custom_catalog(&render_ctx);
            Ok::<_, String>(compared(kind, sides, loaded, &held, &catalog))
        },
        done,
    );
}

/// [`compare`]'s continuation. An answer for a page that started over meanwhile (another
/// design was opened) is dropped whole: no unlock, no window, no page.
/// A stale one opens nothing and says why ([`comparison_is_stale`]).
fn finish_compare(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    (origin, shows_current): (&Origin, bool),
    token: u64,
    answer: Result<(Compared, Option<String>), String>,
) {
    if !deps.page.borrow().is_current(origin.ticket) {
        return;
    }
    set_busy(ui, deps, false);
    if comparison_is_stale(deps.standing(origin), shows_current) {
        if deps.page.borrow().compare_token == token {
            close_diff(ui, deps);
        }
        show_toast(ui, STALE_COMPARE_TEXT, MessageKind::Info);
        return refresh(ui, deps);
    }
    match answer {
        Ok((shown, notes)) => {
            match shown {
                Compared::Pictures(before, after) => open_loaded_compare(*before, *after),
                Compared::Text(view) => show_diff(ui, deps, token, &view),
            }
            if let Some(notes) = notes {
                show_toast(ui, &notes, MessageKind::Warning);
            }
            raise(ui, VARIANTS_COMPARED);
        }
        Err(reason) => {
            if deps.page.borrow().compare_token == token {
                close_diff(ui, deps);
            }
            show_toast(ui, &reason, MessageKind::Error);
            refresh(ui, deps);
        }
    }
}

// --- the text comparison page ----------------------------------------------------------

/// Swaps the variants for the comparison page, empty and marked busy. Returns the token the
/// answer must bring back.
fn open_diff_page(ui: &MainWindow, deps: &Deps, first: &str, second: &str) -> u64 {
    let token = {
        let mut page = deps.page.borrow_mut();
        page.compare_token = page.compare_token.wrapping_add(1);
        page.compare_token
    };
    let model = ui.global::<VariantsModel>();
    model.set_diff_title(diff::title(first, second).into());
    model.set_diff_summary(SharedString::new());
    model.set_diff_rows(ModelRc::default());
    model.set_diff_busy(true);
    model.set_diff_open(true);
    token
}

/// Shows a finished comparison, unless the page was closed or another one was asked for.
fn show_diff(ui: &MainWindow, deps: &Deps, token: u64, view: &DiffView) {
    if deps.page.borrow().compare_token != token {
        return;
    }
    let rows: Vec<VariantDiffRow> = view
        .rows
        .iter()
        .map(|line| VariantDiffRow {
            kind: line.kind,
            old_line: line.old_line.as_str().into(),
            new_line: line.new_line.as_str().into(),
            text: line.text.as_str().into(),
        })
        .collect();
    let model = ui.global::<VariantsModel>();
    model.set_diff_title(view.title.as_str().into());
    model.set_diff_summary(view.summary.as_str().into());
    model.set_diff_rows(ModelRc::new(VecModel::from(rows)));
    model.set_diff_busy(false);
    model.set_diff_open(true);
}

/// Leaves the text comparison and drops any answer still on its way.
pub(super) fn close_diff(ui: &MainWindow, deps: &Rc<Deps>) {
    {
        let mut page = deps.page.borrow_mut();
        page.compare_token = page.compare_token.wrapping_add(1);
    }
    let model = ui.global::<VariantsModel>();
    model.set_diff_open(false);
    model.set_diff_busy(false);
    model.set_diff_rows(ModelRc::default());
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{round_brilliant, steeper_crown},
        *,
    };
    use crate::gui::editor::state::fresh_design_uuid;
    use pleochroma_editor::embedded_material::restore_embedded;

    fn snapshot(birefringence: f64) -> CustomMaterialSnapshot {
        CustomMaterialSnapshot::new(1.62, 0.017, birefringence, None, "Cubic", "Isotropic")
    }

    fn named(name: &str) -> Design {
        let mut design = steeper_crown();
        design.material.name = Some(name.to_owned());
        design
    }

    #[test]
    fn a_text_comparison_copies_the_list_only_for_a_foreign_material() {
        let catalog = vec![GemMaterial::sapphire()];
        let current = (round_brilliant(), None, "Current Design", "");

        let (view, notes) = text_view(
            current.clone(),
            (steeper_crown(), None, "Steeper", ""),
            &[],
            &catalog,
        );
        assert_eq!(
            view,
            diff::compare_designs(
                (&round_brilliant(), "Current Design"),
                (&steeper_crown(), "Steeper"),
                &catalog,
            )
        );
        assert_eq!(notes, None);

        let (view, _) = text_view(
            current.clone(),
            (named("Shared Material"), Some(snapshot(0.0)), "Steeper", ""),
            &[],
            &catalog,
        );
        let restored = restore_embedded(
            "Shared Material".to_owned(),
            snapshot(0.0),
            &catalog,
            None,
            fresh_design_uuid,
        );
        let mut with_gem = catalog.clone();
        with_gem.push(restored.optics.expect("usable"));
        assert_eq!(
            view,
            diff::compare_designs(
                (&round_brilliant(), "Current Design"),
                (&named("Shared Material (from design file)"), "Steeper"),
                &with_gem,
            )
        );

        let (view, _) = text_view(
            current,
            (named("Shared Material"), Some(snapshot(-0.9)), "Steeper", ""),
            &[],
            &catalog,
        );
        assert_eq!(
            view,
            diff::compare_designs(
                (&round_brilliant(), "Current Design"),
                (&named("Shared Material (from design file)"), "Steeper"),
                &catalog,
            )
        );
        assert_eq!(catalog.len(), 1);
    }

    #[test]
    fn a_comparison_reads_the_design_only_when_it_shows_it() {
        assert!(shows_current(Choice::Current, Choice::Variant(1)));
        assert!(shows_current(Choice::Variant(1), Choice::Current));
        assert!(!shows_current(Choice::Variant(1), Choice::Variant(2)));
    }

    #[test]
    fn a_text_comparison_says_which_material_it_could_not_use() {
        let first = (round_brilliant(), None, "Current Design", "");
        let (_, notes) = text_view(
            first.clone(),
            (
                named("Shared Material"),
                Some(snapshot(-0.9)),
                "Broken",
                " Notes: x.",
            ),
            &[],
            &[],
        );
        let notes = notes.expect("the cutter is told");
        assert!(
            notes.starts_with("\"Broken\": Notes: x. 'Shared Material' could not be restored ("),
            "{notes}"
        );

        let (_, notes) = text_view(
            first,
            (named("Shared Material"), Some(snapshot(0.0)), "Broken", ""),
            &[],
            &[],
        );
        assert_eq!(notes, None);
    }
}
