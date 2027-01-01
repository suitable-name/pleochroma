//! The press rule's own samples: each shape that loses a click, and each that does not.

use super::{PressReport, press_thieves};

fn judge(source: &str) -> PressReport {
    press_thieves(&[("sample.slint".to_owned(), source.to_owned())])
}

/// The names of the scopes reported in `source`.
fn named(source: &str) -> Vec<String> {
    judge(source)
        .thieves
        .into_iter()
        .map(|thief| thief.name)
        .collect()
}

/// The heat map as it lost its first click: the area is inside an earlier sibling.
#[test]
fn a_scope_over_an_area_of_an_earlier_sibling_is_reported() {
    let map = "component Map inherits Rectangle {\n    map := Rectangle {\n        \
               touch := TouchArea { clicked => { focus.focus(); } }\n    }\n    \
               focus := FocusScope {\n        key-pressed(event) => { accept }\n    }\n}";
    let report = judge(map);
    assert_eq!(report.scopes, 1);
    assert_eq!(report.thieves.len(), 1);
    assert_eq!(report.thieves[0].name, "focus");
    assert_eq!(report.thieves[0].line, 5);
}

#[test]
fn siblings_containers_and_inherited_scopes_are_reported() {
    let sibling = "component A inherits Rectangle {\n    TouchArea { pointer-event(e) => { } }\n    \
                   late := FocusScope { }\n}";
    assert_eq!(named(sibling), ["late"]);
    let inside = "component B inherits Rectangle {\n    TouchArea {\n        clicked => { }\n        \
                  inner := FocusScope { }\n    }\n}";
    assert_eq!(named(inside), ["inner"]);
    let inherited = "component Keys inherits FocusScope { }\ncomponent C inherits Rectangle {\n    \
                     TouchArea { moved => { } }\n    keys := Keys { width: 100%; }\n}";
    assert_eq!(named(inherited), ["keys"]);
}

#[test]
fn a_scope_that_loses_no_click_passes() {
    for body in [
        "TouchArea { clicked => { } } s := FocusScope { focus-on-click: false; }",
        "TouchArea { clicked => { } } s := FocusScope { width: 0px; height: 0px; }",
        "TouchArea { clicked => { } } s := FocusScope { enabled: false; }",
        "s := FocusScope { } TouchArea { clicked => { } }",
        "s := FocusScope { TouchArea { clicked => { } } }",
        "TouchArea { } s := FocusScope { }",
        "TouchArea { changed has-hover => { } } s := FocusScope { }",
        "VerticalLayout { TouchArea { clicked => { } } s := FocusScope { } }",
        "PopupWindow { TouchArea { clicked => { } } } s := FocusScope { }",
        "// TouchArea { clicked => { } }\n s := FocusScope { }",
    ] {
        let report = judge(&format!("component A inherits Rectangle {{ {body} }}"));
        assert_eq!(report.scopes, 1, "{body}");
        assert_eq!(report.thieves, [], "{body}");
    }
}
