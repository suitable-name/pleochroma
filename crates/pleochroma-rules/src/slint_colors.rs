use crate::{
    Breach, COLOR_LITERAL, SourceText,
    check::{breach, extension},
    lexer::is_word_byte,
};

/// The CSS keywords in `named_colors` of `i-slint-common/color_parsing.rs`, except transparent.
const NAMED_COLORS: &[&str] = &[
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
];

const COLOR_CALLS: &[&str] = &["rgb", "rgba", "hsv", "hsva", "oklch"];

const fn name_byte(byte: u8) -> bool {
    is_word_byte(byte) || byte == b'-'
}

fn hex_end(bytes: &[u8], at: usize) -> Option<usize> {
    let count = bytes[at + 1..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
    let end = at + 1 + count;
    (matches!(count, 3 | 4 | 6 | 8) && !bytes.get(end).copied().is_some_and(name_byte))
        .then_some(end)
}

fn word_color_end(code: &str, at: usize, end: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    if at > 0 && bytes[at - 1] == b'.' {
        return None;
    }
    let word = &code[at..end];
    let next = bytes.get(end);
    if word == "Colors" && next == Some(&b'.') {
        let name = bytes[end + 1..].iter().take_while(|&&byte| name_byte(byte)).count();
        return (name > 0).then_some(end + 1 + name);
    }
    if COLOR_CALLS.contains(&word) && next == Some(&b'(') {
        return Some(end + 1);
    }
    (NAMED_COLORS.binary_search(&word).is_ok() && !matches!(next, Some(b':' | b'(' | b'-')))
        .then_some(end)
}

/// Finds colors written directly in a Slint file. Each breach names the literal or constructor.
#[must_use]
pub fn slint_color_literals(source: &SourceText) -> Vec<Breach> {
    if extension(source.path()) != "slint" {
        return Vec::new();
    }
    let code = source.code();
    let bytes = code.as_bytes();
    let mut at = 0;
    let mut line = 1;
    let mut found = Vec::new();
    while at < bytes.len() {
        let (next, color) = match bytes[at] {
            b'#' => (at + 1, hex_end(bytes, at)),
            b'\n' => {
                line += 1;
                (at + 1, None)
            }
            byte if name_byte(byte) => {
                let end = at + bytes[at..].iter().take_while(|&&byte| name_byte(byte)).count();
                (end, word_color_end(&code, at, end))
            }
            _ => (at + 1, None),
        };
        if let Some(end) = color {
            found.push(breach(source.path(), line, COLOR_LITERAL, &code[at..end]));
            at = end;
        } else {
            at = next;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{NAMED_COLORS, slint_color_literals};
    use crate::{COLOR_LITERAL, SourceText};

    #[test]
    fn color_literals_of_every_form_are_found() {
        let rows: &[(&str, &[&str])] = &[
            ("background: #1e293b; color: #fff; x: #00000055; y: #1234;", &["#1e293b", "#fff", "#00000055", "#1234"]),
            ("c: Colors.gray;", &["Colors.gray"]),
            ("background: red;", &["red"]),
            ("color: x ? black : y;", &["black"]),
            ("c: rgb(1, 2, 3);", &["rgb("]),
            ("c: hsv(1, 1, 1);", &["hsv("]),
            ("c: rgba(1, 2, 3, 0.5);", &["rgba("]),
            ("c: hsva(1, 1, 1, 0.5);", &["hsva("]),
            ("c: oklch(0.5, 0.2, 240);", &["oklch("]),
            ("gradient: @linear-gradient(90deg, white, #000);", &["white", "#000"]),
            ("x: #12345; x: #abcdefg; x: #fff-a; x: #ff;", &[]),
            ("c: transparent; c: Theme.text-on-accent; red: 1px;", &[]),
            ("red-line := Rectangle {} c: root.red; gold(1); x: to-rgb(1);", &[]),
            (r#"text: "red #fff"; // #ffffff white"#, &[]),
            ("", &[]),
        ];
        for &(text, expected) in rows {
            let source = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
            let hits = slint_color_literals(&source);
            assert_eq!(hits.iter().map(|hit| hit.text.as_str()).collect::<Vec<_>>(), expected, "{text}");
            assert!(hits.iter().all(|hit| hit.line == 1 && hit.rule == COLOR_LITERAL));
        }
        let source = SourceText::new("a.slint", "c: transparent;\nc: green;")
            .unwrap_or_else(|| panic!("read sample"));
        assert_eq!(slint_color_literals(&source).first().map(|hit| hit.line), Some(2));
        let other = SourceText::new("a.rs", "let x = red;").unwrap_or_else(|| panic!("read sample"));
        assert_eq!(slint_color_literals(&other), [] as [crate::Breach; 0]);
    }

    #[test]
    fn the_named_colors_are_a_clean_list() {
        assert!(NAMED_COLORS.len() > 140);
        assert!(NAMED_COLORS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(NAMED_COLORS.iter().all(|name| name.bytes().all(|byte| byte.is_ascii_lowercase())));
        for name in ["red", "grey", "rebeccapurple"] {
            assert!(NAMED_COLORS.binary_search(&name).is_ok());
        }
        assert!(NAMED_COLORS.binary_search(&"transparent").is_err());
    }
}
