//! What a video run is asked to do, judged before anything starts: the words that select the
//! videos and the frame rate.

/// The words of `wanted` that are part of no name, letter for letter as the harness compares.
#[must_use]
pub fn unmatched<'a>(wanted: &'a [String], names: &[String]) -> Vec<&'a str> {
    wanted
        .iter()
        .map(String::as_str)
        .filter(|&word| !names.iter().any(|name| name.contains(word)))
        .collect()
}

/// The frame rate `text` asks for; `None` or a blank text is `default`.
///
/// # Errors
///
/// Anything but a whole number from 24 to 60.
pub fn frame_rate(text: Option<&str>, default: u32) -> Result<u32, String> {
    let text = text.map_or("", str::trim);
    if text.is_empty() {
        return Ok(default);
    }
    text.parse::<u32>()
        .ok()
        .filter(|rate| (24..=60).contains(rate))
        .ok_or_else(|| {
            format!(
                "PLEOCHROMA_VIDEOS_FPS is \"{text}\"; it takes a whole number from 24 to 60"
            )
        })
}
