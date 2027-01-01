//! How one pass of a live tracer ended, and the words for a scene that no tracer draws.

use pleochroma::{
    optics::raytracer::transport::PreparedMaterialError, renderer::whitted::WhittedDecline,
};
use std::borrow::Cow;

#[cfg(test)]
pub mod test_materials;

/// How one pass of a live tracer ended.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PassEnd<T = ()> {
    /// Every requested sample is in the buffer.
    Done(T),
    /// The frame's cancellation fired. The buffer may hold a part of the pass; discard it.
    Cancelled,
    /// This scene cannot be drawn. Only an edit can change that.
    Declined(PassDecline),
}

impl<T> PassEnd<T> {
    /// The same end, with `f` applied to what a finished pass holds.
    pub(super) fn map<U>(self, f: impl FnOnce(T) -> U) -> PassEnd<U> {
        match self {
            Self::Done(value) => PassEnd::Done(f(value)),
            Self::Cancelled => PassEnd::Cancelled,
            Self::Declined(reason) => PassEnd::Declined(reason),
        }
    }
}

/// Why no tracer draws the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PassDecline {
    /// The material cannot be prepared for spectral transport.
    Material(PreparedMaterialError),
    /// The image engine declines the scene.
    Engine(WhittedDecline),
}

impl PassDecline {
    /// The sentence the cutter is shown; `material` is the name of the scene's material.
    pub(super) fn sentence(self, material: &str) -> Cow<'static, str> {
        match self {
            Self::Engine(reason) => Cow::Borrowed(reason.message()),
            Self::Material(error) => Cow::Owned(material_refusal(material, error)),
        }
    }
}

/// The sentence for the material `name` that no tracer can draw, the same in the live view and
/// in the export.
#[must_use]
pub fn material_refusal(name: &str, error: PreparedMaterialError) -> String {
    format!("Material '{name}' cannot be rendered: {error}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_has_its_sentence_and_the_other_ends_keep_theirs() {
        assert_eq!(
            PassDecline::Engine(WhittedDecline::UvLamp).sentence("Ruby"),
            WhittedDecline::UvLamp.message()
        );
        assert_eq!(
            PassDecline::Material(PreparedMaterialError::ZonedPathScale).sentence("Ruby"),
            "Material 'Ruby' cannot be rendered: zoned absorption needs a positive finite path \
             scale and per-millimetre coefficients."
        );
        let declined = PassDecline::Engine(WhittedDecline::UvLamp);
        assert_eq!(PassEnd::Done(2).map(|n| n + 1), PassEnd::Done(3));
        assert_eq!(
            PassEnd::<i32>::Cancelled.map(|n| n + 1),
            PassEnd::Cancelled
        );
        assert_eq!(
            PassEnd::<i32>::Declined(declined).map(|n| n + 1),
            PassEnd::Declined(declined)
        );
    }
}
