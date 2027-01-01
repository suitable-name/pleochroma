//! The refusal of a request this computer has no thread for.

/// The refusal of a request this computer has no thread for: the code and the sentence.
///
/// It is over as soon as a thread is free, so it is not a failure of the request.
pub(super) fn refusal(what: &str, error: &dyn std::fmt::Display) -> (u32, String) {
    (
        super::connection::NO_RENDER_CAPACITY_CODE,
        format!(
            "this computer has no thread free for the {what} right now ({error}); try again in a \
             moment"
        ),
    )
}

#[cfg(test)]
mod tests {
    use pleochroma_net::messages::error_codes;

    use super::refusal;

    #[test]
    fn the_refusal_of_a_missing_thread_can_be_tried_again() {
        let (code, message) = refusal("tilt curves", &std::io::Error::other("no threads"));

        assert_eq!(
            (code, message.as_str()),
            (
                16,
                "this computer has no thread free for the tilt curves right now (no threads); \
                 try again in a moment"
            )
        );
        assert_ne!(code, error_codes::TRACE_PANIC);
    }
}
