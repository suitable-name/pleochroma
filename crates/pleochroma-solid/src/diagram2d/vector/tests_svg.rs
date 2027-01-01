//! The SVG output of a printed view: a small well-formedness scan over the markup (balanced
//! tags, escaped text, no stray text), then what each element must hold: one path per weight
//! with one segment per line, one text element per label and the caption, escaped, and numbers
//! with two decimals.

use super::{
    sizes::Measurer,
    tests::{config, count, empty_view, octahedron, print},
    *,
};

/// One element of a scanned SVG, in document order.
pub(super) struct Element {
    /// The tag name.
    pub(super) name: String,
    /// What follows the name inside the opening tag.
    pub(super) attrs: String,
    /// The text directly inside the element.
    pub(super) text: String,
}

impl Element {
    /// The value of attribute `key`, `None` when the element has none.
    pub(super) fn attr(&self, key: &str) -> Option<&str> {
        let marker = format!("{key}=\"");
        // Only a whole name counts: `d` is not the end of `width`.
        let start = self
            .attrs
            .match_indices(&marker)
            .map(|(at, _)| at)
            .find(|&at| at == 0 || self.attrs.as_bytes()[at - 1] == b' ')?;
        let rest = &self.attrs[start + marker.len()..];
        rest.split('"').next()
    }
}

/// Panics unless every `&` of `text` starts one of the five entities of `xml_escape`.
fn assert_entities(text: &str) {
    for (at, _) in text.match_indices('&') {
        let rest = &text[at..];
        assert!(
            ["&amp;", "&lt;", "&gt;", "&quot;", "&#39;"]
                .iter()
                .any(|entity| rest.starts_with(entity)),
            "a raw & in {text:?}"
        );
    }
}

/// Scans `svg` and returns its elements in document order. Panics on markup that is not
/// well-formed: a tag that is not closed, a closing tag that does not match, text outside the
/// root, a raw `&`, `<` or `>` in text, or an attribute value whose quotes do not pair.
pub(super) fn parse_svg(svg: &str) -> Vec<Element> {
    let mut elements: Vec<Element> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find('<') {
        let (text, tail) = rest.split_at(start);
        match open.last() {
            Some(&top) => {
                assert!(!text.contains('>'), "a raw > in {text:?}");
                assert_entities(text);
                elements[top].text.push_str(text);
            }
            None => assert!(text.trim().is_empty(), "text outside the root: {text:?}"),
        }
        let end = tail.find('>').expect("every tag ends with >");
        let tag = &tail[1..end];
        rest = &tail[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let top = open.pop().expect("a closing tag has an open element");
            assert_eq!(elements[top].name, name, "mismatched closing tag");
        } else {
            let (body, self_closing) = tag
                .strip_suffix('/')
                .map_or((tag, false), |body| (body, true));
            let (name, attrs) = body.split_once(' ').unwrap_or((body, ""));
            assert!(!name.is_empty() && !attrs.contains('<'), "bad tag <{tag}>");
            assert!(
                attrs.matches('"').count().is_multiple_of(2),
                "unpaired quote in <{tag}>"
            );
            assert_entities(attrs);
            elements.push(Element {
                name: name.to_string(),
                attrs: attrs.to_string(),
                text: String::new(),
            });
            if !self_closing {
                open.push(elements.len() - 1);
            }
        }
    }
    assert!(open.is_empty(), "{} elements are never closed", open.len());
    assert!(rest.trim().is_empty(), "text after the root: {rest:?}");
    elements
}

/// `value` as the SVG writes a number: two decimals.
fn two_decimals(value: f32) -> String {
    format!("{value:.2}")
}

/// Every view of the octahedron is well-formed SVG with a root, one background rectangle, one
/// path per weight present with one `M..L..` segment per line of that weight (the first at its
/// coordinates), one text element per label then the caption with the view's own coordinates,
/// and nothing else; the output is the same twice. Fails when a line, a label or the caption is
/// dropped or doubled, a tag is left open, or a coordinate moves.
#[test]
fn the_svg_draws_every_line_and_label() {
    let style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    let views = render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    for view in &views {
        let svg = view_to_svg(view);
        let elements = parse_svg(&svg);
        let named = |name: &str| -> Vec<&Element> {
            elements
                .iter()
                .filter(|element| element.name == name)
                .collect()
        };
        let at = &view.caption;
        assert_svg_root(view, &elements);
        assert_eq!(named("svg").len(), 1, "{at}");
        assert_eq!(named("rect").len(), 1, "{at}");
        let paths = named("path");
        assert_svg_paths(view, &paths);
        let texts = named("text");
        assert_svg_texts(view, &texts);
        assert_eq!(
            elements.len(),
            2 + paths.len() + texts.len(),
            "{at}: nothing else"
        );
        assert_eq!(svg, view_to_svg(view), "{at}: deterministic");
    }
}

/// Panics unless the first element of `view`'s SVG is the root with its namespace, view box
/// and label.
fn assert_svg_root(view: &VectorView, elements: &[Element]) {
    let at = &view.caption;
    assert_eq!(elements[0].name, "svg", "{at}");
    assert_eq!(
        elements[0].attr("xmlns"),
        Some("http://www.w3.org/2000/svg"),
        "{at}"
    );
    assert_eq!(
        elements[0].attr("viewBox"),
        Some("0 0 560.00 600.00"),
        "{at}"
    );
    assert_eq!(
        elements[0].attr("aria-label"),
        Some(view.caption.as_str()),
        "{at}"
    );
}

/// Panics unless `paths` holds one path per weight present in `view`, each with one `M..L..`
/// segment per line of its weight, the first at its coordinates, and the weight's stroke width.
fn assert_svg_paths(view: &VectorView, paths: &[&Element]) {
    let at = &view.caption;
    let drawn: Vec<LineWeight> = [
        LineWeight::Leader,
        LineWeight::Tick,
        LineWeight::Edge,
        LineWeight::Outline,
    ]
    .into_iter()
    .filter(|&weight| count(view, weight) > 0)
    .collect();
    assert_eq!(
        paths.len(),
        drawn.len(),
        "{at}: one path per weight present"
    );
    for (path, weight) in paths.iter().zip(drawn) {
        let data = path.attr("d").expect("path data");
        let lines: Vec<&VectorLine> = view
            .lines
            .iter()
            .filter(|line| line.weight == weight)
            .collect();
        assert_eq!(
            data.matches('M').count(),
            lines.len(),
            "{at}: {weight:?} moves"
        );
        assert_eq!(
            data.matches('L').count(),
            lines.len(),
            "{at}: {weight:?} lines"
        );
        let first = lines[0];
        let start = format!(
            "M{} {}L{} {}",
            two_decimals(first.from.0),
            two_decimals(first.from.1),
            two_decimals(first.to.0),
            two_decimals(first.to.1)
        );
        assert!(
            data.starts_with(&start),
            "{at}: {weight:?} path starts {data:.40}"
        );
        assert_eq!(
            path.attr("stroke-width"),
            Some(two_decimals(view.stroke_width(weight)).as_str()),
            "{at}: {weight:?}"
        );
    }
}

/// Panics unless `texts` holds one text per label of `view` and then the caption, each with
/// the label's own text, coordinates and font.
fn assert_svg_texts(view: &VectorView, texts: &[&Element]) {
    let at = &view.caption;
    let mut written: Vec<VectorLabel> = view.labels.clone();
    written.push(view.caption_label.clone());
    assert_eq!(
        texts.len(),
        written.len(),
        "{at}: a text per label and the caption"
    );
    for (element, label) in texts.iter().zip(&written) {
        assert_eq!(element.text, label.text, "{at}");
        assert_eq!(
            element.attr("x"),
            Some(two_decimals(label.x).as_str()),
            "{at}"
        );
        // The baseline sits half the font's cap height below the label's centre.
        let baseline = label.y + label.baseline_drop;
        assert_eq!(
            element.attr("y"),
            Some(two_decimals(baseline).as_str()),
            "{at}"
        );
        assert_eq!(
            element.attr("font-size"),
            Some(two_decimals(label.size).as_str()),
            "{at}"
        );
        assert_eq!(element.attr("font-weight"), Some("400"), "{at}");
    }
    assert_eq!(
        texts[texts.len() - 1].text,
        view.caption,
        "{at}: the caption is last"
    );
}

/// The scan itself fails on broken markup, so the test above cannot pass on it.
#[test]
fn the_well_formedness_scan_rejects_broken_markup() {
    for broken in [
        "<svg><text></svg>",
        "<svg></text></svg>",
        "<svg><text>a & b</text></svg>",
        "<svg><text>a</text>",
        "stray<svg/>",
        "<svg a=\"1></svg>",
    ] {
        assert!(
            std::panic::catch_unwind(|| parse_svg(broken)).is_err(),
            "{broken} was accepted"
        );
    }
    assert_eq!(
        parse_svg("<svg a=\"1\"><rect/><text>x&amp;y</text></svg>").len(),
        3
    );
}

/// Text and the caption go into the SVG escaped: `<`, `>`, `&`, `"` and `'` become entities, so
/// the markup stays well-formed and the text element holds the escaped label. Fails when one of
/// the five is not escaped.
#[test]
fn text_and_the_caption_are_escaped_in_the_svg() {
    let mut measurer = Measurer::new().expect("the font opens");
    let caption = "X&Y \"Z\"";
    let text = "A<B&C>'D\"";
    let view = VectorView {
        caption: caption.to_string(),
        caption_label: measurer
            .measure(caption, 18.0)
            .label(caption, (280.0, 580.0)),
        labels: vec![measurer.measure(text, 10.0).label(text, (100.0, 100.0))],
        ..empty_view()
    };
    let elements = parse_svg(&view_to_svg(&view));
    assert_eq!(
        elements[0].attr("aria-label"),
        Some("X&amp;Y &quot;Z&quot;")
    );
    let texts: Vec<&Element> = elements.iter().filter(|e| e.name == "text").collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0].text, "A&lt;B&amp;C&gt;&#39;D&quot;");
    assert_eq!(texts[1].text, "X&amp;Y &quot;Z&quot;");
}

/// A number has two decimals, and a value that rounds to zero is a plain `0.00`, never `-0.00`.
#[test]
fn numbers_have_two_decimals_and_a_tiny_value_is_a_plain_zero() {
    for (value, text) in [
        (1.234_f32, "1.23"),
        (-2.5, "-2.50"),
        (560.0, "560.00"),
        (0.0, "0.00"),
        (0.004, "0.00"),
        (-0.004, "0.00"),
    ] {
        assert_eq!(number(value).to_string(), text, "{value}");
    }
    let view = VectorView {
        lines: vec![VectorLine {
            from: (-0.001, 1.0),
            to: (2.0, 3.0),
            weight: LineWeight::Edge,
        }],
        ..empty_view()
    };
    let elements = parse_svg(&view_to_svg(&view));
    let path = elements.iter().find(|e| e.name == "path").expect("a path");
    assert_eq!(path.attr("d"), Some("M0.00 1.00L2.00 3.00"));
}
