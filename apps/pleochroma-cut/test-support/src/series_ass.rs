//! The caption file of the vertical pass: the `ass` file ([`ass_file`]) that burns the caption bar,
//! the title and the footer into the picture.

use crate::{
    series_captions::{HEADLINE_SIZE, headline},
    series_plan::{BAR, BAR_RADIUS, CANVAS, FADE_MS, FOOTER_GAP, Plan, Track, to_i64},
};
use std::fmt::Write as _;

/// A time as the `ass` format writes it: `h:mm:ss.cc`.
fn ass_time(ms: u64) -> String {
    format!(
        "{}:{:02}:{:02}.{:02}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000 / 10
    )
}

/// A rounded rectangle as an `ass` drawing.
fn rounded_box((x0, y0, x1, y1): (f64, f64, f64, f64), r: f64) -> String {
    let k = r * 0.5523;
    let p = to_i64;
    format!(
        "m {} {} l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {} \
         l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {}",
        p(x0 + r),
        p(y0),
        p(x1 - r),
        p(y0),
        p(x1 - r + k),
        p(y0),
        p(x1),
        p(y0 + r - k),
        p(x1),
        p(y0 + r),
        p(x1),
        p(y1 - r),
        p(x1),
        p(y1 - r + k),
        p(x1 - r + k),
        p(y1),
        p(x1 - r),
        p(y1),
        p(x0 + r),
        p(y1),
        p(x0 + r - k),
        p(y1),
        p(x0),
        p(y1 - r + k),
        p(x0),
        p(y1 - r),
        p(x0),
        p(y0 + r),
        p(x0),
        p(y0 + r - k),
        p(x0 + r - k),
        p(y0),
        p(x0 + r),
        p(y0)
    )
}

/// `text` without what the `ass` format reads as markup.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\\' => '/',
            '{' => '(',
            '}' => ')',
            '\n' | '\r' => ' ',
            other => other,
        })
        .collect()
}

/// The `ass` file of `plan`: the caption bar with its two lines per step, and the title and the
/// footer while the whole window shows.
#[must_use]
pub fn ass_file(plan: &Plan, track: &Track) -> String {
    let font = clean(&track.font).replace(',', " ");
    // The window as the whole-window shot shows it: a strip across the middle of the canvas.
    let strip_h = plan.geometry.window.1 * plan.geometry.whole;
    let strip_top = (CANVAS.1 - strip_h) / 2.0;
    let strip_bottom = CANVAS.1 - strip_top;
    let mut text = String::new();
    let _ = writeln!(
        text,
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nWrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
        to_i64(CANVAS.0),
        to_i64(CANVAS.1)
    );
    // Colors are &HAABBGGRR: the bar is the app's panel color with its accent as the edge.
    for (name, size, colour, edge, bold, outline, align) in [
        ("Bar", 10, "&H00241A16", "&H00F6823B", 0, 2, 7),
        ("Step", 46, "&H00F8F3F0", "&H00000000", -1, 0, 5),
        ("Detail", 32, "&H00B8A69A", "&H00000000", 0, 0, 5),
        ("Title", HEADLINE_SIZE, "&H00F8F3F0", "&H00100B09", -1, 0, 5),
        ("Footer", 40, "&H00B8A69A", "&H00100B09", 0, 0, 5),
    ] {
        let _ = writeln!(
            text,
            "Style: {name},{font},{size},{colour},&H00000000,{edge},&H00000000,{bold},0,0,0,100,\
             100,0,0,1,{outline},0,{align},0,0,0,1"
        );
    }
    let _ = writeln!(
        text,
        "\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    );
    let fade = format!("\\fad({FADE_MS},{FADE_MS})");
    let middle = to_i64(f64::midpoint(BAR.0, BAR.2));
    let bar = rounded_box(BAR, BAR_RADIUS);
    for (index, (start, title, detail)) in plan.steps.iter().enumerate() {
        let stop = plan.steps.get(index + 1).map_or(plan.end_ms, |next| next.0);
        let (from, to) = (ass_time(*start), ass_time(stop));
        let _ = writeln!(
            text,
            "Dialogue: 0,{from},{to},Bar,,0,0,0,,{{\\an7\\pos(0,0){fade}\\p1}}{bar}{{\\p0}}"
        );
        if detail.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Step,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(f64::midpoint(BAR.1, BAR.3)),
                clean(title)
            );
        } else {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Step,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(BAR.1 + 48.0),
                clean(title)
            );
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Detail,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(BAR.1 + 100.0),
                clean(detail)
            );
        }
    }
    let slow = format!("\\fad({FADE_MS},{})", 2 * FADE_MS);
    let centre = to_i64(CANVAS.0 / 2.0);
    let title = headline(&track.title);
    let title_lines: Vec<String> = title.lines.iter().map(|line| clean(line)).collect();
    // `\N` is the format's line break, so the lines are cleaned before they are joined.
    let title_text = title_lines.join("\\N");
    let title_size = if title.size == HEADLINE_SIZE {
        String::new()
    } else {
        format!("\\fs{}", title.size)
    };
    for (start, stop) in &plan.wholes {
        let (from, to) = (ass_time(*start), ass_time(*stop));
        if !track.title.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Title,,0,0,0,,{{\\an5\\pos({centre},{}){slow}{title_size}}}\
                 {title_text}",
                to_i64(f64::midpoint(BAR.3, strip_top) + 10.0)
            );
        }
        if !track.footer.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Footer,,0,0,0,,{{\\an5\\pos({centre},{}){slow}}}{}",
                to_i64(strip_bottom + FOOTER_GAP),
                clean(&track.footer)
            );
        }
    }
    text
}
