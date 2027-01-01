//! The ticket a color commit is bound to.
//!
//! The color editor solves its rows for one stone: a material, a design, a girdle width and the
//! unit of the host's absorption. "Apply Color" and "Save as Variant" store those rows, so they
//! must find the same stone when they commit. The editor captures a [`ColorTicket`] when it
//! opens its rows and the commit captures another one then; any difference refuses the commit
//! with a sentence, as the stone-pattern editor does for its own target.
//!
//! The design is told apart by its epoch, which only a wholesale replacement bumps (New, Open,
//! Load Selected), not by its generation, which every edit moves: a facet edit made while the
//! editor was open does not change the stone's color.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma::optics::materials::{AbsorptionUnit, GemMaterial};
use pleochroma_editor::lch_color::{ColorSubject, MATERIAL_CHANGED, UNITS_CHANGED, WIDTH_CHANGED};

use crate::{
    bridge::render_thread::{ColorTarget, RenderContext},
    gui::{
        editor::{BUSY_EDIT_TEXT, body_color_combo::host_material, state::EditorState},
        render::render_body_color::PICTURE_SHOWS_DESIGN,
    },
};

/// The stone a set of color rows was solved for ([`ColorSubject`]), its epoch the design's
/// ([`EditorState::design_epoch`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ColorTicket(ColorSubject);

impl ColorTicket {
    /// The ticket of a stone given by its parts.
    pub(super) fn new(
        epoch: u64,
        material: Option<&str>,
        girdle_diameter_mm: Option<f64>,
        host: Option<&GemMaterial>,
    ) -> Self {
        Self(ColorSubject::new(
            epoch,
            material,
            girdle_diameter_mm,
            host,
        ))
    }

    /// The ticket of the open design, with `host` its resolved material.
    pub(super) fn capture(state: &EditorState, host: Option<&GemMaterial>) -> Self {
        Self::new(
            state.design_epoch.load(Ordering::SeqCst),
            state.design.material.name.as_deref(),
            state.design.girdle_diameter_mm,
            host,
        )
    }

    /// The ticket of the open design now, or the sentence for why it cannot be read.
    pub(super) fn now(
        state: &Rc<RefCell<EditorState>>,
        render_ctx: &Arc<Mutex<RenderContext>>,
    ) -> Result<Self, String> {
        let st = state
            .try_borrow()
            .map_err(|_| BUSY_EDIT_TEXT.to_owned())?;
        let ctx = RenderContext::lock(render_ctx);
        let host = host_material(&st.design, &ctx.custom_materials);
        let ticket = Self::capture(&st, host.as_deref());
        drop(host);
        drop(ctx);
        Ok(ticket)
    }

    /// The sentence that refuses a commit made with `self` for the stone `now`, or `None` when it
    /// is the same stone.
    pub(super) fn refusal(&self, now: &Self) -> Option<&'static str> {
        self.0.refusal(&now.0)
    }

    /// Checks the ticket `bound` (`None`: rows that belong to no design, always allowed) against
    /// the open design now.
    ///
    /// # Errors
    ///
    /// The sentence for the cutter: the design is busy, or the stone is not the one the rows
    /// were solved for.
    pub(super) fn check(
        bound: Option<&Self>,
        state: &Rc<RefCell<EditorState>>,
        render_ctx: &Arc<Mutex<RenderContext>>,
    ) -> Result<(), String> {
        let Some(bound) = bound else {
            return Ok(());
        };
        let now = Self::now(state, render_ctx)?;
        bound
            .refusal(&now)
            .map_or(Ok(()), |sentence| Err(sentence.to_owned()))
    }
}

/// The previewed stone a set of view-only color rows was solved for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ViewTicket {
    /// The name of the viewed material; `None` while it cannot be resolved.
    host: Option<String>,
    /// The stone width the picture renders, as bits (a width is compared exactly).
    width_bits: u32,
    /// The unit of the host's absorption; `None` while the material cannot be resolved.
    unit: Option<AbsorptionUnit>,
}

impl ViewTicket {
    /// The ticket of the previewed stone; `None` while the picture shows the linked open design.
    pub(super) fn now(ctx: &RenderContext) -> Option<Self> {
        if ctx.color_target() == ColorTarget::Design {
            return None;
        }
        let host = ctx.color_host();
        Some(Self {
            unit: host.as_ref().map(|host| host.absorption_unit),
            host: host.map(|host| host.name),
            width_bits: ctx.stone_width_mm.to_bits(),
        })
    }

    /// Why rows bound to `bound` cannot be applied to the stone `now`; `None` when it is the
    /// same stone.
    pub(super) fn refusal(bound: Option<&Self>, now: Option<&Self>) -> Option<&'static str> {
        let (Some(bound), Some(now)) = (bound, now) else {
            return Some(PICTURE_SHOWS_DESIGN);
        };
        if bound.host != now.host {
            Some(MATERIAL_CHANGED)
        } else if bound.width_bits != now.width_bits {
            Some(WIDTH_CHANGED)
        } else if bound.unit != now.unit {
            Some(UNITS_CHANGED)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests;
