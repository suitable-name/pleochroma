//! Checks the Fit step's own host selector under both builds.

use crate::{
    scenarios::rough_color_fields::choose_wizard_combo,
    support::{WindowView, reach},
};
use pleochroma_cut::{RoughColourWindow, harness_routes::control::Control};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

const LABEL: &str = "Host Species";
const WAIT: Duration = Duration::from_secs(10);

pub(super) fn check(wizard: &RoughColourWindow) -> Result<(), String> {
    let host = Control::named(LABEL)
        .role(AccessibleRole::Combobox)
        .inside_component(stringify!(ColourFitStep));
    let view = || WindowView::of(stringify!(RoughColourWindow), wizard);
    let physical = cfg!(feature = "physical-color");
    if wizard.get_busy() || wizard.get_show_host_picker() != physical || wizard.get_host_index() != 0 {
        return Err("the restored Fit step did not open on Unknown with its build's host picker setting".to_owned());
    }
    let previous_names = wizard.get_host_names();
    if !physical {
        if !host.find_all(&view()).is_empty() {
            return Err("the host picker should be absent without physical color".to_owned());
        }
        // Expose only this widget fixture after the real Fit step has settled. The feature-on pass
        // uses the catalogue furnished by the wizard itself.
        wizard.set_host_names(ModelRc::new(VecModel::from(vec![
            SharedString::from("Unknown"),
            SharedString::from("Quartz"),
        ])));
        wizard.set_show_host_picker(true);
    }

    let checked = (|| {
        reach("the Fit step has one host picker on Unknown", WAIT, || {
            let fields = Control::named(LABEL).role(AccessibleRole::Combobox).find_all(&view());
            fields.len() == 1
                && host.find_all(&view()).len() == 1
                && fields[0].accessible_enabled() != Some(false)
                && fields[0].accessible_value().as_deref() == Some("Unknown")
        })?;
        let next = wizard.get_host_names().row_data(1).filter(|name| !name.is_empty() && *name != "Unknown")
            .ok_or("the host picker does not offer a named species after Unknown")?;
        choose_and_read_back(wizard, next.as_str(), 0, 1)?;
        choose_and_read_back(wizard, "Unknown", 1, 0)
    })();

    if !physical {
        wizard.set_show_host_picker(false);
        wizard.set_host_names(previous_names);
    }
    checked?;
    if !physical {
        reach("the default Fit step hides the fixture picker again", WAIT, || {
            !wizard.get_show_host_picker() && host.find_all(&view()).is_empty()
                && wizard.get_host_index() == 0
        })?;
    }
    Ok(())
}

fn choose_and_read_back(wizard: &RoughColourWindow, name: &str, from: i32, to: i32) -> Result<(), String> {
    let credit = choose_wizard_combo(wizard, LABEL, name, from, to)?;
    let result = reach(&format!("Fit uses {name} as its host"), WAIT, || {
        !wizard.get_busy() && wizard.get_host_index() == to
    });
    credit.judge(result.is_ok());
    result
}
