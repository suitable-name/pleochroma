//! The Fermi chart of the Physics color section.

use super::*;
use pleochroma_cut_ui_units::{FermiChartUnit, PhysicsFermiColumn, PhysicsFermiLevel};

#[test]
fn each_level_of_the_chart_is_drawn_once_in_its_column() {
    on_ui_thread(|| {
        let ui = FermiChartUnit::new().expect("the unit is built");
        let columns: Vec<PhysicsFermiColumn> = ["Fe", "Ti", "Cr"]
            .into_iter()
            .map(|element| PhysicsFermiColumn {
                element: element.into(),
                caption: "".into(),
                estimated: false,
            })
            .collect();
        ui.set_columns(ModelRc::new(VecModel::from(columns)));
        let levels = [
            (0, 2.5, "Fe3+/Fe2+", false),
            (0, 7.5, "Fe4+/Fe3+", true),
            (1, 5.0, "Ti4+/Ti3+", false),
            (2, 0.0, "A", false),
            (2, 10.0, "B", false),
            (2, 12.0, "C", false),
        ];
        let rows: Vec<PhysicsFermiLevel> = levels
            .into_iter()
            .map(|(column, ev, label, estimated)| PhysicsFermiLevel {
                column,
                ev,
                label: label.into(),
                estimated,
            })
            .collect();
        ui.set_levels(ModelRc::new(VecModel::from(rows)));
        pump(0);

        let at = |label: &str| {
            let found: Vec<ElementHandle> =
                ElementHandle::find_by_accessible_label(&ui, label).collect();
            assert_eq!(found.len(), 1, "{label}");
            found[0].absolute_position()
        };
        for (column, _, label, _) in levels {
            let left = [30.0, 130.0, 230.0][usize::try_from(column).expect("a column")];
            let x = at(label).x;
            assert!(x >= left - 0.5 && x < left + 100.0, "{label}: {x}");
        }
        assert!(at("Fe3+/Fe2+").y > at("Fe4+/Fe3+").y);
        let rise = at("A").y - at("B").y;
        assert!((rise - 124.0).abs() < 0.5, "{rise}");
        assert!((at("C").y - at("B").y).abs() < 0.5);

        let drawn = |id: &str| ElementHandle::find_by_element_id(&ui, id).count();
        assert_eq!(drawn("FermiChart::solid"), 5, "a line for each measured level");
        assert_eq!(drawn("FermiChart::piece"), 3, "dashes for the estimated one");

        ui.set_levels(ModelRc::new(VecModel::from(Vec::<PhysicsFermiLevel>::new())));
        pump(0);
        for element in ["Fe", "Ti", "Cr"] {
            assert!(exists(&ui, element), "{element}");
        }
        assert!(!exists(&ui, "A"));
    });
}
