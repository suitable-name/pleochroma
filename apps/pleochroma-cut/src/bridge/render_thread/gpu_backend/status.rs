//! What the viewport knows about its graphics card, and the banner text derived from it.

use super::PREPARING_STATUS;

/// The text of a card that is not used again in this session.
const RETIRED_STATUS: &str = "CPU fallback (GPU render thread panicked)";

/// What the viewport knows about its graphics card, one fact per field. The text of the banner
/// is derived from them, so no fact can hide a later one for good.
#[derive(Default)]
pub(super) struct CardStatus {
    /// A GPU call panicked. The card is not used again until the program is restarted: a panic
    /// says nothing about the state of the driver, unlike a reported device loss, which
    /// `GpuBackend` recovers from itself.
    pub(super) retired: bool,
    /// The sentence of a device that is lost right now.
    pub(super) lost: Option<String>,
    /// Why the preparation thread could not start.
    pub(super) refused: Option<String>,
    /// The tray effect of this frame that the card cannot trace.
    pub(super) tray: Option<&'static str>,
    /// Whether the preparation worker is running.
    pub(super) preparing: bool,
    /// The Ray-Traced view's own text, and whether that view is the one drawn.
    ray: Option<&'static str>,
    ray_drawn: bool,
}

impl CardStatus {
    /// The banner text: the Ray-Traced view's own while it is drawn, else the first fact that
    /// holds. The preparing text is last, because the window shows no banner for it.
    pub(super) fn text(&self) -> Option<&str> {
        if self.ray_drawn {
            return self.ray;
        }
        if self.retired {
            return Some(RETIRED_STATUS);
        }
        self.lost
            .as_deref()
            .or(self.refused.as_deref())
            .or(self.tray)
            .or_else(|| self.preparing.then_some(PREPARING_STATUS))
    }

    /// The Ray-Traced view is drawn and says `text`.
    pub(super) const fn show_ray(&mut self, text: Option<&'static str>) {
        self.ray = text;
        self.ray_drawn = true;
    }

    /// The Path-Traced view is drawn again.
    pub(super) const fn show_path(&mut self) {
        self.ray = None;
        self.ray_drawn = false;
    }

    /// Nothing waits for a preparation any more.
    pub(super) fn drop_preparing(&mut self) {
        self.preparing = false;
        if self.ray == Some(PREPARING_STATUS) {
            self.ray = None;
        }
    }

    /// Stores whether the device is lost (`Some` reason) or back (`None`). `true` only when a
    /// loss is new.
    pub(super) fn note_loss(&mut self, reason: Option<String>) -> bool {
        let Some(reason) = reason else {
            self.lost = None;
            return false;
        };
        let new = self.lost.is_none();
        if new {
            self.lost = Some(format!("CPU fallback (GPU lost: {reason})"));
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_status_names_the_first_fact_that_holds() {
        const LOST: &str = "CPU fallback (GPU lost: driver reset)";
        let mut card = CardStatus::default();
        assert_eq!(card.text(), None);
        card.preparing = true;
        assert_eq!(card.text(), Some(PREPARING_STATUS));
        card.tray = Some("tray");
        assert_eq!(card.text(), Some("tray"));
        card.refused = Some("refused".into());
        assert_eq!(card.text(), Some("refused"));
        card.note_loss(Some("driver reset".into()));
        assert_eq!(card.text(), Some(LOST));
        card.retired = true;
        assert_eq!(card.text(), Some(RETIRED_STATUS));

        card.retired = false;
        assert_eq!(card.text(), Some(LOST));
        card.note_loss(None);
        assert_eq!(card.text(), Some("refused"));
        card.refused = None;
        assert_eq!(card.text(), Some("tray"));
        card.tray = None;
        assert_eq!(card.text(), Some(PREPARING_STATUS));
        card.preparing = false;
        assert_eq!(card.text(), None);

        card.retired = true;
        card.show_ray(Some("CPU fallback (GPU lost)"));
        assert_eq!(card.text(), Some("CPU fallback (GPU lost)"));
        card.show_ray(None);
        assert_eq!(card.text(), None);
        card.show_path();
        assert_eq!(card.text(), Some(RETIRED_STATUS));
    }

    #[test]
    fn a_loss_is_news_once_and_ends_with_the_device_back() {
        let mut card = CardStatus::default();
        assert!(!card.note_loss(None));
        assert!(card.note_loss(Some("a".into())));
        assert!(!card.note_loss(Some("b".into())));
        assert_eq!(card.text(), Some("CPU fallback (GPU lost: a)"));
        assert!(!card.note_loss(None));
        assert_eq!(card.text(), None);
        assert!(card.note_loss(Some("b".into())));
        assert_eq!(card.text(), Some("CPU fallback (GPU lost: b)"));
    }
}
