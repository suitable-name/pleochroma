//! The second sentence of the Extinction tooltip on the view card.

use super::{
    super::{Scenario, existing_install},
    SHARES, SPLIT, feed_open, open_live_card, show_library_picture,
};
use crate::support::{
    Ctx,
    app::{pump, settle},
};
use pleochroma::color::metrics::{FaceAppearance, LightBudget};
use pleochroma_cut::ViewportModel;
use pleochroma_editor::rating::{MeasuredView, figure_readout};
use slint::ComponentHandle;

/// The scenario of this file.
pub(super) fn scenario() -> Scenario {
    Scenario {
        name: "the_extinction_sentence_names_the_head_share",
        seed: existing_install,
        run: names_the_head_share,
    }
}

/// The card carries the head's part of the face, not the light the head keeps back, and
/// says nothing of an unknown share.
///
/// A tooltip's text reaches no element the harness can read, so the card's own text for screen
/// readers is read, which holds the sentence its tooltip inserts. Fails when the card shows
/// the 23 of the budget, drops a measured zero or writes a share it does not know.
fn names_the_head_share(ctx: &mut Ctx<'_>) {
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    for (dark_by_head, wanted) in [
        (Some(7.0), Some("7 % of the face shows your own shadow.")),
        (Some(0.0), Some("0 % of the face shows your own shadow.")),
        (None, None),
    ] {
        let note = head_note(dark_by_head);
        let viewport = ui.global::<ViewportModel>();
        for _ in 0..10 {
            show_library_picture(&ui);
            viewport.set_figures_extinction_note(note.as_str().into());
            pump(250);
            settle(300);
            if viewport.get_figures_extinction_note().as_str() == note {
                break;
            }
        }
        let said = ctx
            .app
            .main_view()
            .labels()
            .into_iter()
            .find(|label| label.contains("shows your own shadow"));
        ctx.expect(
            said.as_deref() == wanted,
            "extinction-sentence",
            format!("head share {dark_by_head:?}: the card says {said:?}, wanted {wanted:?}"),
        );
    }
    ctx.check_health("face-up card with the head's share of the dark face");
}

/// The sentence the card's bridge builds for a face of which `dark_by_head` % reads dark for
/// the viewer's head, under a budget whose head shadow is 23 %.
fn head_note(dark_by_head: Option<f32>) -> String {
    let withheld = LightBudget {
        brilliance_pct: 40.0,
        glare_pct: 5.0,
        head_shadow_pct: 23.0,
        leak_pct: 30.0,
        dark_sky_pct: 2.0,
        unresolved_pct: 0.0,
        samples: 1,
    };
    let appearance = dark_by_head.map(|extinct_by_head_pct| FaceAppearance {
        lit_pct: 60.0,
        window_pct: 10.0,
        extinct_pct: 30.0,
        extinct_by_head_pct,
    });
    figure_readout(&MeasuredView {
        budget: Some(&withheld),
        appearance: appearance.as_ref(),
        ..MeasuredView::default()
    })
    .extinction_note
}
