//! What of a place in the layout list survives in another list.

use super::ListPlace;

/// One place, the length of the list it is checked against and what is left of it.
struct Case {
    place: ListPlace,
    layouts: usize,
    left: ListPlace,
}

const fn place(result: i32, group: i32, expanded: i32) -> ListPlace {
    ListPlace {
        result,
        group,
        expanded,
    }
}

const fn case(place: ListPlace, layouts: usize, left: ListPlace) -> Case {
    Case {
        place,
        layouts,
        left,
    }
}

#[test]
fn a_place_in_the_list_survives_only_where_the_list_has_it() {
    let cases = [
        case(place(2, 1, 2), 3, place(2, 1, 2)),
        case(place(2, 1, 2), 2, ListPlace::NONE),
        case(place(0, -1, 1), 2, place(0, -1, 1)),
        case(place(-1, 3, 0), 2, place(-1, -1, 0)),
        case(place(1, 0, 5), 2, place(1, 0, -1)),
        case(place(0, 0, 0), 0, ListPlace::NONE),
        case(ListPlace::NONE, 4, ListPlace::NONE),
    ];
    for Case {
        place,
        layouts,
        left,
    } in cases
    {
        assert_eq!(place.within(layouts), left, "{place:?} in {layouts}");
    }
    assert_eq!(ListPlace::default(), ListPlace::NONE);
}
