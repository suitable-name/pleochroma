//! The Variants view's two comparisons: two designs side by side in the compare dialog, or
//! as a text diff on its own page.
//!
//! Every function runs on the page thread. The variants are read from the browser library
//! with `spawn_local`; `VariantsModel.busy` is on from the click until the continuation runs.

use super::{Identity, is_busy, refresh, set_busy, standing, start_operation, texts, with_page};
use crate::{
    VariantDiffRow, VariantsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        compare::{self as compare_window, CompareSide},
        guide::raise,
    },
    storage::LocalFuture,
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    compare_view::session::CompareOrigin,
    guide::solving_events::VARIANTS_COMPARED,
    variants::{
        capture,
        diff::{self, DiffView},
        origin::{Origin, comparison_is_stale},
        rows::{self, Choice, VariantEntry},
        texts::side_notes,
    },
};
use pleochroma_web_core::{
    custom_material_store::StoredCustomMaterial,
    design_meta::uuid_v4_from_bytes,
    document_material::{CarriedMaterial, brought_materials},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// One of the two designs being compared.
#[derive(Clone)]
struct Side {
    choice: Choice,
    label: String,
}

impl Side {
    /// The label the compare dialog puts over this side.
    fn picture_label(&self) -> String {
        match self.choice {
            Choice::Current => texts::picture_label(None),
            Choice::Variant(_) => texts::picture_label(Some(&self.label)),
        }
    }
}

/// The side for `choice`, or `None` when it names a variant that is not in `list`.
fn side_for(choice: Choice, list: &[VariantEntry]) -> Option<Side> {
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

/// How to show the two designs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CompareKind {
    Pictures,
    Text,
}

/// What a comparison brings back.
enum Compared {
    Pictures(Box<CompareSide>, Box<CompareSide>, Vec<GemMaterial>),
    Text(DiffView),
}

/// A compared variant as it was read: the design, its material data and the loader's notes.
type LoadedSide = (Design, Option<CustomMaterialSnapshot>, String);

/// The materials and designs a comparison starts from.
struct CompareStart {
    uuid: String,
    current: Design,
    solved: Option<Vec<SolvedTier>>,
    custom: Vec<GemMaterial>,
    /// The library's records and the open document's own materials, which decide what a
    /// variant's material data comes to.
    records: Vec<StoredCustomMaterial>,
    carried: Vec<CarriedMaterial>,
}

impl CompareStart {
    /// The design `side` stands for.
    fn load_side<'a>(&'a self, side: &'a Side) -> LocalFuture<'a, Result<LoadedSide, String>> {
        Box::pin(async move {
            let Choice::Variant(id) = side.choice else {
                return Ok((self.current.clone(), None, String::new()));
            };
            match crate::storage::library::load_variant(&self.uuid, id).await {
                Ok(Some(variant)) => capture::stored_design_with_notes(&variant.design_text)
                    .map_err(|reason| format!("\"{}\": {reason}", side.label)),
                Ok(None) => Err(texts::VARIANT_GONE_TEXT.to_owned()),
                Err(error) => Err(format!("\"{}\": {}", side.label, error.user_text())),
            }
        })
    }
}

pub(super) fn compare_pictures(ctx: &Ctx) {
    compare(ctx, CompareKind::Pictures);
}

pub(super) fn compare_text(ctx: &Ctx) {
    compare(ctx, CompareKind::Text);
}

/// The two sides the compare boxes name, saying why not when they do not.
fn chosen_sides(ctx: &Ctx) -> Option<(Side, Side)> {
    let ui = ctx.ui.upgrade()?;
    let model = ui.global::<VariantsModel>();
    let (first_index, second_index) = (model.get_compare_first(), model.get_compare_second());
    let chosen = with_page(|page| rows::resolve_pair(&page.choices, first_index, second_index));
    let (first_choice, second_choice) = match chosen {
        Ok(pair) => pair,
        Err(sentence) => {
            show_message(ctx, MessageKind::Info, sentence);
            return None;
        }
    };
    let sides = with_page(|page| {
        (
            side_for(first_choice, &page.list),
            side_for(second_choice, &page.list),
        )
    });
    let (Some(first), Some(second)) = sides else {
        show_message(ctx, MessageKind::Info, texts::VARIANT_GONE_TEXT);
        refresh(ctx);
        return None;
    };
    Some((first, second))
}

/// The open design, its solved masts and the custom materials at the click.
fn snapshot(ctx: &Ctx) -> Option<CompareStart> {
    let Ok(app) = ctx.state.try_borrow() else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return None;
    };
    let identity = Identity::of(&app);
    let Some(uuid) = identity.uuid else {
        show_message(ctx, MessageKind::Info, texts::NO_DESIGN_TEXT);
        return None;
    };
    let Some(state) = app.design.as_ref() else {
        show_message(ctx, MessageKind::Info, texts::NO_DESIGN_TEXT);
        return None;
    };
    Some(CompareStart {
        uuid,
        current: state.session.design.clone(),
        solved: app.current_solved().map(<[SolvedTier]>::to_vec),
        custom: app.custom_materials.clone(),
        records: app.custom_records.clone(),
        carried: state.carried.clone(),
    })
}

fn compare(ctx: &Ctx, kind: CompareKind) {
    if is_busy(ctx) {
        return;
    }
    let Some((first, second)) = chosen_sides(ctx) else {
        return;
    };
    let Some(start) = snapshot(ctx) else {
        return;
    };
    let Some(origin) = start_operation(ctx) else {
        return;
    };
    // Only the text comparison has a page the cutter can leave before the answer.
    let token =
        (kind == CompareKind::Text).then(|| open_diff_page(ctx, &first.label, &second.label));
    let shows_current = first.choice == Choice::Current || second.choice == Choice::Current;
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer = async {
            let (mut before, before_data, before_notes) = start.load_side(&first).await?;
            let (mut after, after_data, after_notes) = start.load_side(&second).await?;
            let notes = side_notes([(&first.label, &before_notes), (&second.label, &after_notes)]);
            // A comparison only looks: what a side brings stays with the comparison.
            let brought = brought_materials(
                [(&mut before, before_data), (&mut after, after_data)],
                &start.records,
                &start.carried,
                &start.custom,
                || uuid_v4_from_bytes(crate::platform::random_bytes()),
            );
            let shown = match kind {
                CompareKind::Pictures => {
                    let before_solved = if first.choice == Choice::Current {
                        start.solved.clone()
                    } else {
                        None
                    };
                    let after_solved = if second.choice == Choice::Current {
                        start.solved.clone()
                    } else {
                        None
                    };
                    Compared::Pictures(
                        Box::new(CompareSide {
                            label: first.picture_label(),
                            design: Rc::new(before),
                            solved: before_solved,
                        }),
                        Box::new(CompareSide {
                            label: second.picture_label(),
                            design: Rc::new(after),
                            solved: after_solved,
                        }),
                        brought,
                    )
                }
                CompareKind::Text => {
                    let mut custom = start.custom.clone();
                    custom.extend(brought);
                    Compared::Text(diff::compare_designs(
                        (&before, &first.label),
                        (&after, &second.label),
                        &custom,
                    ))
                }
            };
            Ok::<_, String>((shown, notes))
        }
        .await;
        finish_compare(&c, (&origin, shows_current), token, answer);
    });
}

/// [`compare`]'s continuation. An answer for a page that started over meanwhile (another
/// design was opened) is dropped whole: no unlock, no dialog, no page. A text answer whose
/// comparison page was left is dropped too: it shows nothing, says nothing and reports no
/// comparison. A stale one opens nothing and says why ([`comparison_is_stale`]).
fn finish_compare(
    ctx: &Ctx,
    (origin, shows_current): (&Origin, bool),
    token: Option<u64>,
    answer: Result<(Compared, Option<String>), String>,
) {
    if with_page(|page| page.ticket()) != origin.ticket {
        return;
    }
    set_busy(ctx, false);
    if token.is_some_and(|token| with_page(|page| page.compare_token != token)) {
        return refresh(ctx);
    }
    if comparison_is_stale(standing(ctx, origin), shows_current) {
        if token.is_some() {
            close_diff(ctx);
        }
        show_message(ctx, MessageKind::Info, texts::STALE_COMPARE_TEXT);
        return refresh(ctx);
    }
    match answer {
        Ok((shown, notes)) => {
            match shown {
                Compared::Pictures(before, after, brought) => {
                    compare_window::open_view_only(
                        ctx,
                        *before,
                        *after,
                        CompareOrigin::Variants,
                        brought,
                    );
                }
                Compared::Text(view) => show_diff(ctx, &view),
            }
            if let Some(notes) = notes {
                show_message(ctx, MessageKind::Warning, &notes);
            }
            raise(ctx, VARIANTS_COMPARED);
        }
        Err(reason) => {
            if token.is_some() {
                close_diff(ctx);
            }
            show_message(ctx, MessageKind::Error, &reason);
            refresh(ctx);
        }
    }
}

// --- the text comparison page ----------------------------------------------------------

/// Swaps the variants for the comparison page, empty and marked busy. Returns the token the
/// answer must bring back.
fn open_diff_page(ctx: &Ctx, first: &str, second: &str) -> u64 {
    let token = with_page(|page| {
        page.compare_token = page.compare_token.wrapping_add(1);
        page.compare_token
    });
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<VariantsModel>();
        model.set_diff_title(diff::title(first, second).into());
        model.set_diff_summary(SharedString::new());
        model.set_diff_rows(ModelRc::default());
        model.set_diff_busy(true);
        model.set_diff_open(true);
    }
    token
}

/// Shows a finished comparison.
fn show_diff(ctx: &Ctx, view: &DiffView) {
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
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<VariantsModel>();
        model.set_diff_title(view.title.as_str().into());
        model.set_diff_summary(view.summary.as_str().into());
        model.set_diff_rows(ModelRc::new(VecModel::from(rows)));
        model.set_diff_busy(false);
        model.set_diff_open(true);
    }
}

/// Leaves the text comparison and drops any answer still on its way.
pub(super) fn close_diff(ctx: &Ctx) {
    with_page(|page| {
        page.compare_token = page.compare_token.wrapping_add(1);
    });
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<VariantsModel>();
        model.set_diff_open(false);
        model.set_diff_busy(false);
        model.set_diff_rows(ModelRc::default());
    }
}
