//! Window checks of the tables that build only the rows in view and of the words the pages share.

use super::support::settings_page;
use crate::{
    gui_parts::{expect, labelled, window},
    model, s,
};
use pleochroma_worker::gui::app::{
    DeviceRowData, DevicesState, JobRowData, JobsState, RcAllowedRow, RcConnectedRow, RenderState,
};
use slint::{ComponentHandle, ModelExt, ModelRc, VecModel};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use uiprobe::{ElementHandle, prelude::*, screenshot};

/// Element searches skip clipped rows, even if an eager layout built them all. Count
/// distinct indices read by the repeater as well as rows visible in the window.
#[derive(Default)]
pub(super) struct Reads(Rc<RefCell<BTreeSet<usize>>>);

impl Reads {
    pub(super) fn model<T: Clone + 'static>(&self, rows: Vec<T>) -> ModelRc<T> {
        let indexed: Vec<_> = rows.into_iter().enumerate().collect();
        let seen = self.0.clone();
        ModelRc::new(VecModel::from(indexed).map(move |(index, row)| {
            seen.borrow_mut().insert(index);
            row
        }))
    }
}

/// The table of `row` shows rows and read only some of the 300 entries of its model.
pub(super) fn few_rows(reads: &Reads, window: &crate::AppWindow, row: &str) -> Result<(), Finding> {
    let visible = ElementHandle::find_by_element_type_name(window, row).count();
    let read = reads.0.borrow().len();
    expect(visible > 0, &format!("the table of {row} shows no rows"))?;
    expect(
        visible <= read && read < 100,
        &format!("the table of {row} shows {visible} rows and read {read} of 300 entries"),
    )
}

/// The Devices table and the two tables of Render computers are lists that build the
/// rows in view, like the Jobs table.
pub(super) fn long_device_and_render_tables_build_few_rows() -> Result<(), Finding> {
    let devices = window(1)?;
    let rows: Vec<DeviceRowData> = (0..300)
        .map(|n| DeviceRowData {
            name: s(&format!("Device {n}")),
            fingerprint: s(&format!("{n:064x}")),
            ..DeviceRowData::default()
        })
        .collect();
    let device_reads = Reads::default();
    devices
        .global::<DevicesState>()
        .set_devices(device_reads.model(rows));
    pump(300);
    few_rows(&device_reads, &devices, "DeviceRow")?;

    let render = window(2)?;
    let state = render.global::<RenderState>();
    let connected: Vec<RcConnectedRow> = (0..300)
        .map(|n| RcConnectedRow {
            id: n,
            name: s(&format!("Computer {n}")),
            ..RcConnectedRow::default()
        })
        .collect();
    let allowed: Vec<RcAllowedRow> = (0..300)
        .map(|n| RcAllowedRow {
            name: s(&format!("Allowed {n}")),
            fingerprint: s(&format!("{n:064x}")),
            ..RcAllowedRow::default()
        })
        .collect();
    // Both capped lists must be in the outer viewport, including the second table
    // below the local computer settings and the connected computers.
    screenshot::set_window_size(render.window(), (1024, 1600), crate::SCALE);
    let connected_reads = Reads::default();
    let allowed_reads = Reads::default();
    state.set_loaded(true);
    state.set_connected(connected_reads.model(connected));
    state.set_allowed(allowed_reads.model(allowed));
    pump(300);
    few_rows(&connected_reads, &render, "ConnectedRow")?;
    few_rows(&allowed_reads, &render, "AllowedRow")?;

    let jobs = window(3)?;
    let job_rows: Vec<JobRowData> = (0..300)
        .map(|n| JobRowData {
            id: s(&format!("{n:032x}")),
            label: s(&format!("Job {n}")),
            owner: s("Pixel"),
            state: 2,
            ..JobRowData::default()
        })
        .collect();
    let job_reads = Reads::default();
    jobs.global::<JobsState>()
        .set_jobs(job_reads.model(job_rows));
    pump(300);
    few_rows(&job_reads, &jobs, "JobRow")
}

/// The render mode has the same words wherever it is chosen: Render computers and Help
/// another coordinator offer the three of them, Tools the two it has, and none has a list of its
/// own.
pub(super) fn the_render_mode_has_the_same_words_on_every_page() -> Result<(), Finding> {
    for (page, name) in [(2, "Render computers"), (7, "Help another coordinator")] {
        let window = window(page)?;
        for word in ["GPU + CPU", "GPU only", "CPU only"] {
            expect(
                !labelled(&window, word).is_empty(),
                &format!("{name} does not offer {word}"),
            )?;
        }
    }
    let tools = window(8)?;
    for word in ["GPU + CPU", "CPU only"] {
        expect(
            !labelled(&tools, word).is_empty(),
            &format!("Tools does not offer {word}"),
        )?;
    }
    expect(
        labelled(&tools, "GPU only").is_empty(),
        "Tools offers a mode its choice has not",
    )
}

/// The cache setting of Storage has one name, "Asset cache size", and no second heading
/// for it.
pub(super) fn the_cache_setting_has_one_name() -> Result<(), Finding> {
    let (window, _, _) = settings_page(4)?;
    expect(
        !labelled(&window, "Asset cache size").is_empty(),
        "the cache setting is not named Asset cache size",
    )?;
    expect(
        labelled(&window, "Environment maps cache").is_empty(),
        "the cache setting has a second name",
    )
}

/// The chip of a running job names the render, never a phone (the owner may be a
/// computer).
pub(super) fn a_running_row_does_not_claim_a_phone() -> Result<(), Finding> {
    let window = window(3)?;
    let state = window.global::<JobsState>();
    state.set_count_running(1);
    state.set_running(model(vec![JobRowData {
        id: s(&format!("{:032x}", 1)),
        owner: s("Studio PC"),
        label: s("Final render"),
        state: 1,
        ..JobRowData::default()
    }]));
    pump(300);
    expect(
        !labelled(&window, "Render in progress").is_empty(),
        "a running job shows no render chip",
    )?;
    expect(
        labelled(&window, "Phone").is_empty(),
        "a running job claims its owner is a phone",
    )
}
