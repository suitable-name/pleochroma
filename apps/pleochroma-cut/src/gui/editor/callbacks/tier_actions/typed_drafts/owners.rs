//! Who applies each kind of typed draft. The order of the table is the order of the commits.

use slint::{ComponentHandle, Model, SharedString};

use crate::{
    EditorModel, LookAngle, MainWindow, RiFieldModel, SettingsModel, TrialsModel, TuneModel,
    gui::render::look_angles::shown_text as shown_angle,
};

/// The owner of one kind of draft.
pub(super) struct DraftOwner {
    /// The part of the id before the first `:`.
    pub kind: &'static str,
    /// The design's text now for the key; `None` when what it names is gone.
    pub saved: fn(&MainWindow, &str) -> Option<SharedString>,
    /// Applies the text: "" or the sentence why not.
    pub commit: fn(&MainWindow, &str, SharedString) -> SharedString,
    /// Told when `saved` gives `None`; "" for a kind without a key, which cannot go.
    pub gone: &'static str,
}

/// The owners, in the order their drafts are applied.
pub(super) static OWNERS: &[DraftOwner] = &[
    DraftOwner {
        kind: "tier-angle",
        saved: tier_angle_saved,
        commit: |ui, key, text| {
            ui.global::<EditorModel>()
                .invoke_commit_tier_angle(key.into(), text)
        },
        gone: "The tier is gone, so the text typed for it was dropped.",
    },
    DraftOwner {
        kind: "stone-width",
        saved: |ui, _| {
            Some(
                ui.global::<EditorModel>()
                    .get_design_girdle_diameter_text(),
            )
        },
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_stone_width(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "specific-gravity",
        saved: |ui, _| {
            Some(
                ui.global::<EditorModel>()
                    .get_design_specific_gravity_text(),
            )
        },
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_specific_gravity(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "ri-override",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_design_ri_override_text()),
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_ri_override(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "tune-angle",
        saved: crate::gui::editor::tune_panel::saved_angle,
        commit: |ui, key, text| {
            ui.global::<TuneModel>()
                .invoke_commit_angle(key.into(), text)
        },
        gone: "The tier was removed or follows a relation now, so the angle typed for it was dropped.",
    },
    DraftOwner {
        kind: "tier-note",
        saved: |ui, key| saved_annotation(ui, key, false),
        commit: |ui, key, text| {
            ui.global::<EditorModel>()
                .invoke_commit_tier_note(key.into(), text)
        },
        gone: "The tier is gone, so the text typed for it was dropped.",
    },
    DraftOwner {
        kind: "tier-cheater",
        saved: |ui, key| saved_annotation(ui, key, true),
        commit: |ui, key, text| {
            ui.global::<EditorModel>()
                .invoke_commit_tier_cheater(key.into(), text)
        },
        gone: "The tier is gone, so the text typed for it was dropped.",
    },
    DraftOwner {
        kind: "design-title",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_design_title()),
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_design_title(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "design-headers",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_design_extra_headers()),
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_design_headers(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "design-footnotes",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_design_footnotes()),
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_design_footnotes(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "index-offset",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_design_gear_index_offset()),
        commit: |ui, _, text| {
            ui.global::<EditorModel>()
                .invoke_commit_index_offset(text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "printed-vol-w3",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_printed_vol_w3_text()),
        commit: |ui, _, text| commit_printed(ui, "vol-w3", text),
        gone: "",
    },
    DraftOwner {
        kind: "printed-lw",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_printed_lw_text()),
        commit: |ui, _, text| commit_printed(ui, "lw", text),
        gone: "",
    },
    DraftOwner {
        kind: "printed-cw",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_printed_cw_text()),
        commit: |ui, _, text| commit_printed(ui, "cw", text),
        gone: "",
    },
    DraftOwner {
        kind: "printed-pw",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_printed_pw_text()),
        commit: |ui, _, text| commit_printed(ui, "pw", text),
        gone: "",
    },
    DraftOwner {
        kind: "printed-hw",
        saved: |ui, _| Some(ui.global::<EditorModel>().get_printed_hw_text()),
        commit: |ui, _, text| commit_printed(ui, "hw", text),
        gone: "",
    },
    DraftOwner {
        kind: "ri-low",
        saved: |ui, _| Some(ui.global::<RiFieldModel>().get_typed_low()),
        commit: |ui, _, text| {
            ui.global::<RiFieldModel>()
                .invoke_commit_ri_end("ri-low".into(), text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "ri-high",
        saved: |ui, _| Some(ui.global::<RiFieldModel>().get_typed_high()),
        commit: |ui, _, text| {
            ui.global::<RiFieldModel>()
                .invoke_commit_ri_end("ri-high".into(), text)
        },
        gone: "",
    },
    DraftOwner {
        kind: "trial-note",
        saved: crate::gui::editor::trials::saved_note,
        commit: |ui, key, text| {
            ui.global::<TrialsModel>()
                .invoke_commit_trial_note(key.into(), text)
        },
        gone: "The trial is gone, so the note typed for it was dropped.",
    },
    DraftOwner {
        kind: "light-azimuth",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::LightAzimuth)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::LightAzimuth, text),
        gone: "",
    },
    DraftOwner {
        kind: "light-elevation",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::LightElevation)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::LightElevation, text),
        gone: "",
    },
    DraftOwner {
        kind: "map-rotation",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::MapRotation)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::MapRotation, text),
        gone: "",
    },
    DraftOwner {
        kind: "stone-tilt",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::StoneTilt)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::StoneTilt, text),
        gone: "",
    },
    DraftOwner {
        kind: "stone-turn",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::StoneTurn)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::StoneTurn, text),
        gone: "",
    },
    DraftOwner {
        kind: "stone-spin",
        saved: |ui, _| Some(shown_angle(ui, LookAngle::StoneSpin)),
        commit: |ui, _, text| commit_angle(ui, LookAngle::StoneSpin, text),
        gone: "",
    },
];

/// Commits the text typed in the degree box of `angle`.
fn commit_angle(ui: &MainWindow, angle: LookAngle, text: SharedString) -> SharedString {
    ui.global::<SettingsModel>()
        .invoke_commit_look_angle(angle, text)
}

/// Commits the printed proportion with this key.
fn commit_printed(ui: &MainWindow, key: &str, text: SharedString) -> SharedString {
    ui.global::<EditorModel>()
        .invoke_commit_printed_proportion(key.into(), text)
}

/// The note, or with `cheater` the cheater offset, the design holds for the tier with this
/// identity; `None` when the tier is gone.
fn saved_annotation(ui: &MainWindow, identity: &str, cheater: bool) -> Option<SharedString> {
    let model = ui.global::<EditorModel>();
    if model.invoke_tier_form_row(identity.into()) < 0 {
        return None;
    }
    let revision = model.get_tier_form_revision();
    Some(model.invoke_saved_tier_annotation(identity.into(), cheater, revision))
}

/// The angle the tier table holds for the tier with this identity.
fn tier_angle_saved(ui: &MainWindow, identity: &str) -> Option<SharedString> {
    let model = ui.global::<EditorModel>();
    let row = usize::try_from(model.invoke_tier_form_row(identity.into())).ok()?;
    Some(model.get_tiers().row_data(row)?.angle_full)
}

/// The owner of the draft `id` and the key in it.
#[must_use]
pub(super) fn owner_of(id: &str) -> Option<(&'static DraftOwner, &str)> {
    let (kind, key) = id.split_once(':').unwrap_or((id, ""));
    OWNERS
        .iter()
        .find(|owner| owner.kind == kind)
        .map(|owner| (owner, key))
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, SharedString};

    use super::{OWNERS, owner_of};
    use crate::{EditorModel, MainWindow, RiFieldModel};

    /// One commit: the callback, the key and the text.
    type Commit = (&'static str, String, String);

    fn recorder(log: &Rc<RefCell<Vec<Commit>>>, callback: &'static str) -> impl Fn(&str, SharedString) + 'static {
        let log = Rc::clone(log);
        move |key, text| {
            log.borrow_mut()
                .push((callback, key.to_owned(), text.to_string()));
        }
    }

    #[test]
    fn each_text_of_the_sheet_has_its_saved_text_and_its_commit() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();
            model.set_design_title("title".into());
            model.set_design_extra_headers("headers".into());
            model.set_design_footnotes("footnotes".into());
            model.set_design_gear_index_offset("offset".into());
            model.set_printed_vol_w3_text("vol".into());
            model.set_printed_lw_text("lw".into());
            model.set_printed_cw_text("cw".into());
            model.set_printed_pw_text("pw".into());
            model.set_printed_hw_text("hw".into());
            let range = ui.global::<RiFieldModel>();
            range.set_typed_low("1.54".into());
            range.set_typed_high("1.80".into());

            let log = Rc::new(RefCell::new(Vec::<Commit>::new()));
            let plain = |callback| {
                let record = recorder(&log, callback);
                move |text: SharedString| -> SharedString {
                    record("", text);
                    SharedString::default()
                }
            };
            model.on_commit_design_title(plain("title"));
            model.on_commit_design_headers(plain("headers"));
            model.on_commit_design_footnotes(plain("footnotes"));
            model.on_commit_index_offset(plain("offset"));
            let record = recorder(&log, "printed");
            model.on_commit_printed_proportion(move |key, text| {
                record(&key, text);
                SharedString::default()
            });
            let record = recorder(&log, "range");
            range.on_commit_ri_end(move |key, text| {
                record(&key, text);
                SharedString::default()
            });

            let rows = [
                ("design-title", "title", "title", ""),
                ("design-headers", "headers", "headers", ""),
                ("design-footnotes", "footnotes", "footnotes", ""),
                ("index-offset", "offset", "offset", ""),
                ("printed-vol-w3", "vol", "printed", "vol-w3"),
                ("printed-lw", "lw", "printed", "lw"),
                ("printed-cw", "cw", "printed", "cw"),
                ("printed-pw", "pw", "printed", "pw"),
                ("printed-hw", "hw", "printed", "hw"),
                ("ri-low", "1.54", "range", "ri-low"),
                ("ri-high", "1.80", "range", "ri-high"),
            ];
            let first = OWNERS
                .iter()
                .position(|row| row.kind == "design-title")
                .expect("the sheet has rows");
            let kinds: Vec<&str> = OWNERS[first..first + rows.len()]
                .iter()
                .map(|row| row.kind)
                .collect();
            assert_eq!(kinds, rows.map(|row| row.0));

            for (kind, saved, callback, key) in rows {
                let (owner, rest) = owner_of(kind).expect("the kind has a row");
                assert_eq!((owner.saved)(&ui, rest), Some(saved.into()), "{kind}");
                assert_eq!((owner.commit)(&ui, rest, "typed".into()), "", "{kind}");
                assert_eq!(
                    log.take(),
                    [(callback, key.to_owned(), "typed".to_owned())],
                    "{kind}"
                );
                assert_eq!(owner.gone, "", "{kind}");
            }
        });
    }

    #[test]
    fn the_angle_boxes_have_the_last_rows_of_the_table() {
        let (owner, key) = owner_of("trial-note:7").expect("the kind has a row");
        assert_eq!((owner.kind, key), ("trial-note", "7"));
        assert_eq!(
            owner.gone,
            "The trial is gone, so the note typed for it was dropped."
        );
        let angles = [
            "light-azimuth",
            "light-elevation",
            "map-rotation",
            "stone-tilt",
            "stone-turn",
            "stone-spin",
        ];
        let last: Vec<&str> = OWNERS[OWNERS.len() - angles.len()..]
            .iter()
            .map(|row| row.kind)
            .collect();
        assert_eq!(last, angles);
    }
}
