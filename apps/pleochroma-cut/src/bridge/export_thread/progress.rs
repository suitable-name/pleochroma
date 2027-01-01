//! What an in-flight picture reports: [`ExportProgress`].

use crate::bridge::solve_note::with_solve_note;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{borrow::Cow, collections::BTreeSet};

/// One message of an in-flight picture.
pub enum ExportProgress {
    /// The stone shadow is being computed; `fraction` (0 to 1) is of that build, not of the
    /// picture.
    Shadow {
        /// How far the build has come, 0 to 1.
        fraction: f32,
    },
    /// Samples were traced.
    Tracing(TracingTick),
    /// The diagnostics pass runs; `fraction` is the picture's bar.
    Diagnostics {
        /// The picture's bar, 0 to 1.
        fraction: f32,
    },
    /// One sentence for the cutter. It says nothing about the progress.
    Note(String),
    /// The picture has lost light, because a crystal boundary solve failed. Said once per
    /// picture.
    LostLight,
}

impl ExportProgress {
    /// The sentence for the cutter, when this message carries one.
    #[must_use]
    pub fn into_note(self) -> Option<String> {
        match self {
            Self::Note(text) => Some(text),
            Self::LostLight => with_solve_note(None, true).map(Cow::into_owned),
            Self::Shadow { .. } | Self::Tracing(_) | Self::Diagnostics { .. } => None,
        }
    }
}

/// The samples of a picture so far.
pub struct TracingTick {
    /// The picture's bar, 0 to 1. An adaptive render moves it to 1 when its tiles are clean early.
    pub fraction: f32,
    /// Samples completed so far.
    pub samples_done: u32,
    /// Samples the picture will take in total.
    pub samples_total: u32,
    /// A small sRGB thumbnail of the accumulation so far, when the rate limit of `preview`
    /// allows a new one.
    pub preview: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// `forward` for every message, but for a `Note` or `LostLight` only the first time its
/// sentence comes.
pub(in crate::bridge::export_thread) fn said_once<'a>(
    said: &'a mut BTreeSet<String>,
    mut forward: impl FnMut(ExportProgress) + 'a,
) -> impl FnMut(ExportProgress) + 'a {
    move |message| match message {
        ExportProgress::Note(text) => {
            if said.insert(text.clone()) {
                forward(ExportProgress::Note(text));
            }
        }
        ExportProgress::LostLight => {
            let sentence = ExportProgress::LostLight.into_note();
            if sentence.is_some_and(|text| said.insert(text)) {
                forward(ExportProgress::LostLight);
            }
        }
        other => forward(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(fraction: f32, done: u32, total: u32) -> ExportProgress {
        ExportProgress::Tracing(TracingTick {
            fraction,
            samples_done: done,
            samples_total: total,
            preview: None,
        })
    }

    #[test]
    fn only_a_note_gives_a_note() {
        assert_eq!(
            ExportProgress::Note("Slow.".to_owned()).into_note(),
            Some("Slow.".to_owned())
        );
        assert_eq!(ExportProgress::Shadow { fraction: 0.5 }.into_note(), None);
        assert_eq!(tick(0.5, 5, 10).into_note(), None);
        assert_eq!(
            ExportProgress::Diagnostics { fraction: 0.75 }.into_note(),
            None
        );
    }

    #[test]
    fn the_loss_is_one_sentence_wherever_it_is_shown() {
        assert_eq!(
            ExportProgress::LostLight.into_note().as_deref(),
            Some("Some pixels are missing light because a crystal boundary solve failed.")
        );

        let mut said = BTreeSet::new();
        let mut out = Vec::new();
        // Two pictures of one sweep.
        for _ in 0..2 {
            let mut send = said_once(&mut said, |message| out.push(message));
            send(ExportProgress::LostLight);
            send(tick(0.5, 5, 10));
        }
        let lost = out
            .iter()
            .filter(|message| matches!(message, ExportProgress::LostLight))
            .count();
        let ticks = out
            .iter()
            .filter(|message| matches!(message, ExportProgress::Tracing(_)))
            .count();
        assert_eq!((lost, ticks), (1, 2));
    }

    #[test]
    fn a_sentence_is_forwarded_once_and_every_other_message_always() {
        let note = |text: &str| ExportProgress::Note(text.to_owned());
        let mut said = BTreeSet::new();
        let mut out = Vec::new();
        {
            let mut send = said_once(&mut said, |message| out.push(message));
            send(note("a"));
            send(tick(0.5, 5, 10));
            send(note("a"));
            send(note("b"));
            send(ExportProgress::Shadow { fraction: 0.5 });
            send(ExportProgress::Diagnostics { fraction: 0.75 });
            send(note("a"));
        }
        {
            // The next frame of a sweep.
            let mut send = said_once(&mut said, |message| out.push(message));
            send(note("a"));
            send(note("c"));
        }
        let words: Vec<String> = out
            .into_iter()
            .map(|message| match message {
                ExportProgress::Shadow { fraction } => format!("shadow {fraction}"),
                ExportProgress::Tracing(tick) => format!("tick {}", tick.samples_done),
                ExportProgress::Diagnostics { .. } => "diagnostics".to_owned(),
                ExportProgress::Note(text) => format!("note {text}"),
                ExportProgress::LostLight => "lost light".to_owned(),
            })
            .collect();
        assert_eq!(
            words,
            ["note a", "tick 5", "note b", "shadow 0.5", "diagnostics", "note c"]
        );
        assert_eq!(
            said.into_iter().collect::<Vec<_>>(),
            ["a".to_owned(), "b".to_owned(), "c".to_owned()]
        );
    }
}
