//! Which draft of the Custom editor a "Save as Variant..." was asked for.

use std::rc::Rc;

use super::AxisEditor;

/// The editor and draft one save was asked for ([`AxisEditor::begin_save`]).
///
/// Holding it keeps the identity of that draft alive, so no later draft can be taken for it.
#[derive(Debug)]
pub struct SaveTicket(Rc<()>);

impl AxisEditor {
    /// Starts a save of the draft as it is now. An earlier save that is still waiting is no
    /// longer the current one: the newest request wins, in whatever order they finish.
    pub fn begin_save(&mut self) -> SaveTicket {
        self.draft = Rc::default();
        SaveTicket(Rc::clone(&self.draft))
    }

    /// Whether this is still the editor and the draft `ticket` was given for: not reopened, no
    /// slider or picker change and no newer save since.
    #[must_use]
    pub fn holds(&self, ticket: &SaveTicket) -> bool {
        Rc::ptr_eq(&self.draft, &ticket.0)
    }
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_core::MaterialSelection;

    use super::super::AxisEditor;

    fn editor() -> AxisEditor {
        AxisEditor::open(&MaterialSelection::default(), None, 7.0, 10.5)
    }

    /// Fails if a changed draft, a newer save or a reopened editor still holds an old
    /// save's ticket.
    #[test]
    fn a_ticket_holds_for_its_own_draft_only() {
        let mut open = editor();
        let first = open.begin_save();
        assert!(open.holds(&first));
        // Setting the value the row already has is no new draft.
        let same = open.active_lch();
        open.set_active_lch(same);
        assert!(open.holds(&first));

        open.set_active_lch([same[0] + 1.0, same[1], same[2]]);
        assert!(!open.holds(&first), "a newer draft");

        let second = open.begin_save();
        let third = open.begin_save();
        assert!(!open.holds(&second), "a newer save");
        assert!(open.holds(&third));
        assert!(!editor().holds(&third), "a reopened editor");
    }
}
