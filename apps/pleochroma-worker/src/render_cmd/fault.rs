//! Why a render could not run or complete, as data.
//!
//! The command line and the window put the same fault into different words: the command line
//! names its flags (`--width`, `--scene`), the window names its fields. [`RenderFault`] carries
//! the facts; [`RenderFault::cli_words`] and [`RenderFault::window_words`] each word them.

use crate::validate;
use std::path::PathBuf;

/// The message of a render stopped through its cancel flag.
pub const CANCELLED: &str = "rendering was cancelled";

/// Hard cap on `render`'s `--samples`.
///
/// Unlike `serve`'s much smaller [`validate::MAX_SAMPLES_PER_REQUEST`] (one batch of a
/// larger accumulation), this is the total spp for one whole image traced locally by a
/// trusted invocation -- a fat-finger guard, not a `DoS` boundary.
pub const MAX_CLI_SAMPLES: u32 = 1_000_000;

/// What is wrong with the width, height or sample count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamFault {
    /// A width or a height of 0.
    NoSize,
    /// More pixels than the limit.
    TooManyPixels {
        /// The width asked for.
        width: u32,
        /// The height asked for.
        height: u32,
    },
    /// A sample count of 0.
    NoSamples,
    /// More samples than [`MAX_CLI_SAMPLES`].
    TooManySamples(u32),
}

impl ParamFault {
    /// The fault in the words of the command line.
    #[must_use]
    pub fn cli_words(self) -> String {
        match self {
            Self::NoSize => "--width and --height must both be positive".to_owned(),
            Self::TooManyPixels { width, height } => format!(
                "--width x --height ({width}x{height} = {} px) exceeds the maximum of {} px",
                u64::from(width) * u64::from(height),
                validate::MAX_PIXELS
            ),
            Self::NoSamples => "--samples must be positive".to_owned(),
            Self::TooManySamples(got) => {
                format!("--samples must be <= {MAX_CLI_SAMPLES} (got {got})")
            }
        }
    }

    /// The fault in the words of the window's fields.
    #[must_use]
    pub fn window_words(self) -> String {
        match self {
            Self::NoSize => "Width and height must both be at least 1.".to_owned(),
            Self::TooManyPixels { width, height } => format!(
                "{width} x {height} is too large. The most is {} pixels.",
                validate::MAX_PIXELS
            ),
            Self::NoSamples => "Samples must be at least 1.".to_owned(),
            Self::TooManySamples(_) => format!("Samples can be at most {MAX_CLI_SAMPLES}."),
        }
    }
}

/// Checks the width, height and sample count of a render.
///
/// # Errors
///
/// The first thing wrong with the values.
pub fn check_render_params(width: u32, height: u32, samples: u32) -> Result<(), ParamFault> {
    if width == 0 || height == 0 {
        return Err(ParamFault::NoSize);
    }
    if u64::from(width) * u64::from(height) > u64::from(validate::MAX_PIXELS) {
        return Err(ParamFault::TooManyPixels { width, height });
    }
    if samples == 0 {
        return Err(ParamFault::NoSamples);
    }
    if samples > MAX_CLI_SAMPLES {
        return Err(ParamFault::TooManySamples(samples));
    }
    Ok(())
}

/// Why a render did not produce its picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderFault {
    /// It was stopped through its cancel flag.
    Cancelled,
    /// The width, height or samples are not usable.
    Params(ParamFault),
    /// The Ray-Traced engine takes only 1, 4, 8 or 16 samples.
    RaySamples,
    /// The scene is lit by an HDR environment map, whose bytes only a network job can supply.
    HdrScene {
        /// The scene file.
        scene: PathBuf,
        /// The map's content hash, in hex.
        hash: String,
        /// The map's width.
        width: u32,
        /// The map's height.
        height: u32,
    },
    /// Anything else, already in plain words (a file that cannot be read, a scene the checks
    /// refuse, a picture that cannot be written).
    Failed(String),
}

impl From<String> for RenderFault {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

impl From<ParamFault> for RenderFault {
    fn from(fault: ParamFault) -> Self {
        Self::Params(fault)
    }
}

impl RenderFault {
    /// The fault in the words of the command line.
    #[must_use]
    pub fn cli_words(&self) -> String {
        match self {
            Self::Cancelled => CANCELLED.to_owned(),
            Self::Params(fault) => fault.cli_words(),
            Self::RaySamples => "Ray-Traced --samples must be 1, 4, 8 or 16 AA taps".to_owned(),
            Self::HdrScene {
                scene,
                hash,
                width,
                height,
            } => format!(
                "scene {} is lit by an HDR map (hash {hash}, {width}x{height}), but \
                 `render` has no way to supply its bytes -- that only happens over the network via \
                 `serve`/`join`; a --scene file for `render` must use the studio rig",
                scene.display()
            ),
            Self::Failed(text) => text.clone(),
        }
    }

    /// The fault in the words of the window: no flag names, no command names.
    #[must_use]
    pub fn window_words(&self) -> String {
        match self {
            Self::Cancelled => CANCELLED.to_owned(),
            Self::Params(fault) => fault.window_words(),
            Self::RaySamples => "The Ray-Traced engine takes 1, 4, 8 or 16 samples.".to_owned(),
            Self::HdrScene { width, height, .. } => format!(
                "This scene is lit by an HDR map ({width} x {height}). This page \
                 cannot supply the map's picture, so the scene needs the studio lighting here."
            ),
            Self::Failed(text) => text.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_fault() -> Vec<RenderFault> {
        vec![
            RenderFault::Params(ParamFault::NoSize),
            RenderFault::Params(ParamFault::TooManyPixels {
                width: 100_000,
                height: 100_000,
            }),
            RenderFault::Params(ParamFault::NoSamples),
            RenderFault::Params(ParamFault::TooManySamples(MAX_CLI_SAMPLES + 1)),
            RenderFault::RaySamples,
            RenderFault::HdrScene {
                scene: PathBuf::from("scene.json"),
                hash: "ab".repeat(32),
                width: 2048,
                height: 1024,
            },
        ]
    }

    /// The window never shows a flag name, a command name or a rig word of the command
    /// line, whatever the fault.
    #[test]
    fn the_window_words_never_name_the_command_line() {
        for fault in every_fault() {
            let text = fault.window_words();
            for banned in ["--", "`", "render`", "serve", "join", "--scene"] {
                assert!(!text.contains(banned), "{fault:?} says {text:?}");
            }
            assert_ne!(text, "");
        }
    }

    /// The command line keeps the words it always had, flag names included.
    #[test]
    fn the_command_line_keeps_its_flags_in_its_words() {
        assert_eq!(
            RenderFault::Params(ParamFault::NoSize).cli_words(),
            "--width and --height must both be positive"
        );
        assert_eq!(
            RenderFault::Params(ParamFault::NoSamples).cli_words(),
            "--samples must be positive"
        );
        assert!(
            RenderFault::Params(ParamFault::TooManySamples(2_000_000))
                .cli_words()
                .contains("--samples must be <= 1000000 (got 2000000)")
        );
        let hdr = every_fault().pop().unwrap().cli_words();
        assert!(hdr.contains("a --scene file for `render` must use the studio rig"));
    }

    #[test]
    fn the_parameter_check_finds_the_first_fault() {
        assert_eq!(check_render_params(0, 8, 4), Err(ParamFault::NoSize));
        assert_eq!(check_render_params(8, 8, 0), Err(ParamFault::NoSamples));
        assert_eq!(
            check_render_params(8, 8, MAX_CLI_SAMPLES + 1),
            Err(ParamFault::TooManySamples(MAX_CLI_SAMPLES + 1))
        );
        assert_eq!(check_render_params(8, 8, 4), Ok(()));
    }
}
