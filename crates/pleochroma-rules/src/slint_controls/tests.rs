use super::{MouseOnly, mouse_only};
use crate::{SlintTree, SourceText};

fn found(text: &str) -> Vec<MouseOnly> {
    let source = SourceText::new("a.slint", text).expect("a Slint sample");
    mouse_only(&SlintTree::new(&source))
}

fn hit(component: &str, line: usize) -> MouseOnly {
    MouseOnly {
        component: component.to_owned(),
        line,
    }
}

#[test]
fn a_place_only_the_mouse_can_press_is_found() {
    const AREA: &str = "TouchArea { clicked => { root.go(); } }";
    let one = |body: &str| format!("component A inherits Rectangle {{\n{body}\n}}\n");
    let button = |inside: &str| {
        format!(
            "FocusScope {{\nRectangle {{\naccessible-role: button;\n{inside}\n{AREA}\n}}\n}}"
        )
    };
    let cases: [(String, Vec<MouseOnly>); 11] = [
        (one(AREA), vec![hit("A", 2)]),
        (one(&format!("{AREA}\nKitPress {{ }}")), Vec::new()),
        (one(&format!("{AREA}\nfs := FocusScope {{ }}")), Vec::new()),
        (one(&format!("FocusScope {{\n{AREA}\n}}")), Vec::new()),
        (one("TouchArea { }"), Vec::new()),
        (one("TouchArea { moved => { } }"), Vec::new()),
        (one(&button("")), vec![hit("A", 6)]),
        (one(&button("KitPress { }")), Vec::new()),
        (one(&format!("Shield {{\n{AREA}\n}}")), Vec::new()),
        (
            format!(
                "component A inherits Rectangle {{ }}\ncomponent B inherits Rectangle {{\n{AREA}\n}}\n"
            ),
            vec![hit("B", 3)],
        ),
        (one(&format!("// {AREA}")), Vec::new()),
    ];
    for (at, (text, expected)) in cases.iter().enumerate() {
        assert_eq!(&found(text), expected, "case {}: {text}", at + 1);
    }
}
