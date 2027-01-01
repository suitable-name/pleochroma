//! What the Color Pattern window's Stone view says about its picture, for both front ends.

/// The sentence the Stone view shows on the stage; empty for none.
///
/// The Slice and Crystal views (`stone_shown` false) draw no traced picture, so they show
/// nothing.
#[must_use]
pub const fn stage_notice(sentence: Option<&str>, stone_shown: bool) -> &str {
    match sentence {
        Some(sentence) if stone_shown => sentence,
        _ => "",
    }
}

/// Why the Stone picture failed, and what the picture on screen has to say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageMessages {
    failure: Option<String>,
    note: Option<String>,
}

impl StageMessages {
    /// The picture could not be made: `sentence` says why. The note of an earlier picture
    /// is dropped.
    pub fn failed(&mut self, sentence: String) {
        self.failure = Some(sentence);
        self.note = None;
    }

    /// Replaces the note of the picture (what its renderer leaves out, or light it lost).
    pub fn noted(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// A picture arrived, so an earlier failure no longer holds.
    pub fn drawn(&mut self) {
        self.failure = None;
    }

    /// Why the picture failed, while no later one has arrived.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The failure, else the note of the picture.
    #[must_use]
    pub fn sentence(&self) -> Option<&str> {
        self.failure().or(self.note.as_deref())
    }

    /// [`Self::sentence`] under the rule of [`stage_notice`].
    #[must_use]
    pub fn shown(&self, stone_shown: bool) -> &str {
        stage_notice(self.sentence(), stone_shown)
    }
}

#[cfg(test)]
mod tests {
    use super::{StageMessages, stage_notice};

    /// The sentence shows on the Stone view only.
    ///
    /// Fails when the Slice or Crystal view keeps the sentence of the Stone picture.
    #[test]
    fn the_stage_sentence_shows_on_the_stone_view_only() {
        assert_eq!(stage_notice(Some("a sentence"), true), "a sentence");
        assert_eq!(stage_notice(Some("a sentence"), false), "");
        assert_eq!(stage_notice(None, true), "");
    }

    /// A failure stays readable until a picture arrives, and no note of an earlier
    /// picture outlives a failure.
    ///
    /// Fails when a new note or a new scene hides the failure, when an arrived picture keeps
    /// it, or when the failure leaves the earlier note behind.
    #[test]
    fn a_failure_stays_until_a_picture_arrives() {
        let mut messages = StageMessages::default();
        messages.noted(Some("left out".to_owned()));
        assert_eq!(messages.shown(true), "left out");
        assert_eq!(messages.failure(), None);

        messages.failed("could not be drawn".to_owned());
        assert_eq!(messages.shown(true), "could not be drawn");
        assert_eq!(messages.shown(false), "");

        // A new scene handed to the renderer is not yet a picture.
        messages.noted(Some("left out again".to_owned()));
        assert_eq!(messages.shown(true), "could not be drawn");

        messages.drawn();
        assert_eq!(messages.shown(true), "left out again");
        assert_eq!(messages.failure(), None);

        messages.failed("could not be drawn".to_owned());
        messages.drawn();
        assert_eq!(messages.shown(true), "");
    }
}
