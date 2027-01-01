//! From a layer's number to the row it stands in now, and to the action on it.

use super::{
    order::{LayerId, stored_to_row},
    session::{PatternAction, PatternSession},
};

/// The list row of layer `id`; `None` for a layer that is gone. The base has number 0.
#[must_use]
pub fn row_of(session: &PatternSession, id: i32) -> Option<usize> {
    let stored = session.index_of_layer(LayerId::from_number(id))?;
    Some(stored_to_row(stored, session.pattern().zones.len()))
}

/// The name of layer `id`; `None` for a layer that is gone.
#[must_use]
pub fn name_of(session: &PatternSession, id: i32) -> Option<String> {
    let stored = session.index_of_layer(LayerId::from_number(id))?;
    session.pattern().zone(stored).map(|zone| zone.name.clone())
}

/// The rename of layer `id`; `None` for a layer that is gone.
///
/// The session itself drops a blank or unchanged name.
#[must_use]
pub fn rename_action(session: &PatternSession, id: i32, text: String) -> Option<PatternAction> {
    Some(PatternAction::RenameRow(row_of(session, id)?, text))
}

/// The action `of` makes from the row layer `id` stands in now; `None` for a layer that is gone.
#[must_use]
pub fn layer_action(
    session: &PatternSession,
    id: i32,
    of: impl FnOnce(usize) -> PatternAction,
) -> Option<PatternAction> {
    row_of(session, id).map(of)
}

/// The drop of layer `id` at list position `to`; `None` for a negative position and a layer that
/// is gone.
#[must_use]
pub fn reorder_action(session: &PatternSession, id: i32, to: i32) -> Option<PatternAction> {
    let to = usize::try_from(to).ok()?;
    layer_action(session, id, |from| PatternAction::ReorderRow(from, to))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::material::pattern::{
        ColorPattern, PatternAxis, TemplateId, allowed_rank, template,
    };

    use super::*;
    use crate::color_pattern::session::{PatternContext, PatternTarget};

    fn context<'a>(
        host: &'a GemMaterial,
        presets: &'a [(String, ColorPattern)],
    ) -> PatternContext<'a> {
        PatternContext {
            host,
            rank: allowed_rank(host, false),
            user_variants: &[],
            presets,
            unreadable: &[],
            stone_width_mm: 7.0,
            own: None,
        }
    }

    /// The base "Background" and the layers "Band 1" to "Band 4".
    fn banded(ctx: &PatternContext<'_>) -> PatternSession {
        PatternSession::new(
            template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
            PatternTarget::Stone,
            false,
            ctx,
        )
    }

    fn names(session: &PatternSession) -> Vec<String> {
        session
            .pattern()
            .zones
            .iter()
            .map(|zone| zone.name.clone())
            .collect()
    }

    #[test]
    fn a_layer_is_found_by_its_number() {
        let host = GemMaterial::diamond();
        let presets = [];
        let ctx = context(&host, &presets);
        let mut session = banded(&ctx);
        let id = session.layer_at(2).expect("Band 2").number();
        let renamed = |row| Some(PatternAction::RenameRow(row, "Rim".to_owned()));
        assert_eq!(row_of(&session, id), Some(2));
        assert_eq!(name_of(&session, id).as_deref(), Some("Band 2"));
        assert_eq!(rename_action(&session, id, "Rim".to_owned()), renamed(2));

        session.apply(PatternAction::ReorderRow(2, 0), &ctx, 0.0);
        assert_eq!(row_of(&session, id), Some(0));
        assert_eq!(name_of(&session, id).as_deref(), Some("Band 2"));
        assert_eq!(rename_action(&session, id, "Rim".to_owned()), renamed(0));

        session.apply(PatternAction::DeleteRow(0), &ctx, 1000.0);
        assert_eq!(row_of(&session, id), None);
        assert_eq!(name_of(&session, id), None);
        assert_eq!(rename_action(&session, id, "Rim".to_owned()), None);

        assert_eq!(row_of(&session, 0), Some(3));
        assert_eq!(name_of(&session, 0).as_deref(), Some("Background"));
        assert_eq!(rename_action(&session, 0, "Rim".to_owned()), renamed(3));
        assert_eq!(row_of(&session, -1), None);
        assert_eq!(name_of(&session, -1), None);
        assert_eq!(rename_action(&session, -1, "Rim".to_owned()), None);
    }

    #[test]
    fn a_layer_action_takes_the_row_the_layer_stands_in_now() {
        let host = GemMaterial::diamond();
        let presets = [];
        let ctx = context(&host, &presets);
        let mut session = banded(&ctx);
        let id = session.layer_at(4).expect("Band 4").number();
        let calls = Cell::new(0);
        let duplicate = |session: &PatternSession| {
            layer_action(session, id, |row| {
                calls.set(calls.get() + 1);
                PatternAction::DuplicateRow(row)
            })
        };
        assert_eq!(duplicate(&session), Some(PatternAction::DuplicateRow(0)));

        session.apply(PatternAction::MoveRow(0, 1), &ctx, 0.0);
        let held = (names(&session), session.can_undo());
        assert_eq!(duplicate(&session), Some(PatternAction::DuplicateRow(1)));
        assert_eq!(
            reorder_action(&session, id, 0),
            Some(PatternAction::ReorderRow(1, 0))
        );
        assert_eq!(reorder_action(&session, id, -1), None);
        assert_eq!((names(&session), session.can_undo()), held);

        session.apply(PatternAction::DeleteRow(1), &ctx, 1000.0);
        let held = (names(&session), session.can_undo());
        assert_eq!(duplicate(&session), None);
        assert_eq!(reorder_action(&session, id, 0), None);
        assert_eq!(calls.get(), 2, "no action is made for a layer that is gone");
        assert_eq!(
            layer_action(&session, 0, PatternAction::SelectRow),
            Some(PatternAction::SelectRow(3))
        );
        assert_eq!((names(&session), session.can_undo()), held);
    }
}
