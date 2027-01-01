//! Seams of the UI harness into the Color Pattern editor (`harness_support::PatternSide`); compiled
//! only with the `ui-harness` feature, not part of the app.

use super::session::HostSlot;
use crate::gui::optics::draft_session::DraftSession;

/// How many Stone renders the editor of `drafts`' window has asked for; 0 without one.
pub fn harness_render_requests(drafts: &DraftSession) -> u32 {
    HostSlot::of(drafts)
        .host()
        .map_or(0, |host| host.preview.asked.get())
}

/// The drafts of one more main window that open the editor with the vault and render context of
/// `like`'s window; `None` before `like`'s window set its dialog callbacks up.
pub fn harness_second_drafts(like: &DraftSession) -> Option<DraftSession> {
    let deps = HostSlot::of(like).deps()?;
    let drafts = DraftSession::default();
    HostSlot::of(&drafts).set_handles(deps.handles());
    Some(drafts)
}
