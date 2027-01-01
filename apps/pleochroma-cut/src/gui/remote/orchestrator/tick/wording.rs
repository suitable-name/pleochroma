//! The sentences of the live picture's coordinator: what the cutter is told when it cannot help
//! and what stands as the picture's stage.

use crate::bridge::remote::remote_render::Down;

/// How a sentence about a chunk that could not be sent begins.
pub(super) const NOT_SENT: &str = "The live picture could not be sent to the coordinator";
/// What a refused denoise pass or guide prepass could not do.
pub(super) const NOT_DENOISED: &str = "The coordinator's picture could not be denoised";
/// What a refused redraw or decode could not do.
pub(super) const NOT_DRAWN: &str = "The coordinator's picture could not be drawn";
/// Why nothing was sent: the view has no size.
pub(super) const NO_SIZE: &str = "the view has no size yet";
/// Why nothing was sent: the material of the scene is not known.
pub(super) const NO_MATERIAL: &str = "the material is not known";
/// Why nothing was sent: the system refused a thread.
pub(super) const NO_THREAD: &str = "no thread could be started";

/// Who the sentence is about: the coordinator's name, or "The coordinator" without one.
fn subject(name: &str) -> String {
    if name.is_empty() {
        "The coordinator".to_owned()
    } else {
        name.to_owned()
    }
}

/// Whose something is: "Studio PC's", or "the coordinator's" without a name.
fn owner(name: &str) -> String {
    if name.is_empty() {
        "the coordinator's".to_owned()
    } else {
        format!("{name}'s")
    }
}

/// `name` refused the finished-picture transfer of the live view.
pub(super) fn full_data_instead(name: &str) -> String {
    format!(
        "{} cannot send finished pictures for the live view. It sends full data instead.",
        subject(name)
    )
}

/// Nothing could be sent, for `reason`.
pub(super) fn cannot_send(reason: &str) -> String {
    format!("{NOT_SENT}: {reason}. The next change tries again.")
}

/// The picture's render stage while `name` builds its shader cache: "Preparing Studio PC's
/// graphics card... 12 of 40", without the counts when `total == 0`.
#[must_use]
pub(super) fn preparing_card(name: &str, done: u32, total: u32) -> String {
    let owner = owner(name);
    if total == 0 {
        format!("Preparing {owner} graphics card...")
    } else {
        format!(
            "Preparing {owner} graphics card... {} of {total}",
            done.min(total)
        )
    }
}

/// Why `name` does not render the live picture and who renders it instead.
pub(super) fn cannot_help(name: &str, cause: Down) -> String {
    let subject = subject(name);
    match cause {
        Down::NoAnswer => format!(
            "{subject} cannot be reached. This computer renders the live picture. Test \
             Connection in File > Remote Rendering... says why."
        ),
        Down::NoCapacity => format!(
            "{subject} has no computer that can render right now. This computer renders the \
             live picture."
        ),
        Down::Request => {
            format!("{subject} could not render the live picture. This computer renders it.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every result of [`cannot_help`] with a name and without one.
    fn cannot_help_rows() -> [(String, &'static str); 6] {
        [
            (
                cannot_help("Studio PC", Down::NoAnswer),
                "Studio PC cannot be reached. This computer renders the live picture. Test \
                 Connection in File > Remote Rendering... says why.",
            ),
            (
                cannot_help("", Down::NoAnswer),
                "The coordinator cannot be reached. This computer renders the live picture. \
                 Test Connection in File > Remote Rendering... says why.",
            ),
            (
                cannot_help("Studio PC", Down::NoCapacity),
                "Studio PC has no computer that can render right now. This computer renders the \
                 live picture.",
            ),
            (
                cannot_help("", Down::NoCapacity),
                "The coordinator has no computer that can render right now. This computer \
                 renders the live picture.",
            ),
            (
                cannot_help("Studio PC", Down::Request),
                "Studio PC could not render the live picture. This computer renders it.",
            ),
            (
                cannot_help("", Down::Request),
                "The coordinator could not render the live picture. This computer renders it.",
            ),
        ]
    }

    #[test]
    fn the_sentences_of_the_live_view_name_the_coordinator() {
        let mut rows = vec![
            (
                full_data_instead("Studio PC"),
                "Studio PC cannot send finished pictures for the live view. It sends full data \
                 instead.",
            ),
            (
                full_data_instead(""),
                "The coordinator cannot send finished pictures for the live view. It sends full \
                 data instead.",
            ),
            (
                cannot_send(NO_SIZE),
                "The live picture could not be sent to the coordinator: the view has no size \
                 yet. The next change tries again.",
            ),
            (
                cannot_send(NO_MATERIAL),
                "The live picture could not be sent to the coordinator: the material is not \
                 known. The next change tries again.",
            ),
            (
                cannot_send(NO_THREAD),
                "The live picture could not be sent to the coordinator: no thread could be \
                 started. The next change tries again.",
            ),
            (
                preparing_card("Studio PC", 12, 40),
                "Preparing Studio PC's graphics card... 12 of 40",
            ),
            (
                preparing_card("Studio PC", 3, 0),
                "Preparing Studio PC's graphics card...",
            ),
            (
                preparing_card("", 0, 0),
                "Preparing the coordinator's graphics card...",
            ),
            (
                preparing_card("Studio PC", 50, 40),
                "Preparing Studio PC's graphics card... 40 of 40",
            ),
            (
                NOT_SENT.to_owned(),
                "The live picture could not be sent to the coordinator",
            ),
            (
                NOT_DENOISED.to_owned(),
                "The coordinator's picture could not be denoised",
            ),
            (
                NOT_DRAWN.to_owned(),
                "The coordinator's picture could not be drawn",
            ),
        ];
        rows.extend(cannot_help_rows());
        for (text, expected) in rows {
            assert_eq!(text, expected);
            let lower = text.to_lowercase();
            for old in ["worker", "the remote", "remote computer"] {
                assert!(!lower.contains(old), "{text}");
            }
        }
    }

    #[test]
    fn the_message_names_the_coordinator_and_the_cause() {
        for (name, subject) in [("Studio PC", "Studio PC"), ("", "The coordinator")] {
            assert_eq!(
                cannot_help(name, Down::NoAnswer),
                format!(
                    "{subject} cannot be reached. This computer renders the live picture. Test \
                     Connection in File > Remote Rendering... says why."
                )
            );
            assert_eq!(
                cannot_help(name, Down::NoCapacity),
                format!(
                    "{subject} has no computer that can render right now. This computer renders \
                     the live picture."
                )
            );
            assert_eq!(
                cannot_help(name, Down::Request),
                format!("{subject} could not render the live picture. This computer renders it.")
            );
        }
    }
}
