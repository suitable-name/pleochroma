//! The design names that export file names and render jobs carry.

use crate::{
    LibraryModel, MainWindow,
    bridge::render_thread::{DesignNames, PlanesOwner, RenderContext},
    gui::editor::open_design_names,
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// The names of the stone in the picture, which is not always the catalogue row open in the
/// library panel. `RenderContext::planes_owner` says where the planes came from, and each owner
/// has its own source:
///
/// - a library design: the detail pane, only while it shows that same row;
/// - a job view: the names of its job (`RenderContext::job_design`);
/// - the editor: the open design ([`open_design_names`]).
///
/// The built-in placeholder cut, a stale selection and an editor that cannot be read get
/// [`DesignNames::untitled`].
pub(in crate::gui) fn design_naming(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> DesignNames {
    let detail = ui.global::<LibraryModel>().get_current_detail();
    let row = (
        i64::from(detail.id),
        DesignNames {
            title: detail.title.to_string(),
            designer: detail.designer.to_string(),
            shape: detail.shape.to_string(),
            ri: detail.ri.to_string(),
        },
    );
    let (planes_owner, job_design) = {
        let ctx = RenderContext::lock(render_ctx);
        (ctx.planes_owner, ctx.job_design.clone())
    };
    names_for(planes_owner, row, job_design, || {
        open_design_names(&RenderContext::custom_catalog(render_ctx))
    })
}

/// The names for the stone in the picture. `row`: the library design of the detail pane with
/// its id.
fn names_for(
    owner: PlanesOwner,
    row: (i64, DesignNames),
    job: Option<DesignNames>,
    open: impl FnOnce() -> Option<DesignNames>,
) -> DesignNames {
    let (row_id, row_names) = row;
    let found = match owner {
        PlanesOwner::Catalogue { entry_id } if entry_id == row_id => Some(row_names),
        PlanesOwner::Job { .. } => job,
        PlanesOwner::Editor { .. } => open(),
        PlanesOwner::Builtin | PlanesOwner::Catalogue { .. } => None,
    };
    found.unwrap_or_else(DesignNames::untitled)
}

#[cfg(test)]
mod tests {
    use super::{DesignNames, PlanesOwner, names_for};
    use std::cell::Cell;

    fn titled(title: &str) -> DesignNames {
        DesignNames {
            title: title.to_string(),
            ..DesignNames::default()
        }
    }

    #[test]
    fn the_names_come_from_the_stone_in_the_picture() {
        let untitled = DesignNames::untitled();
        let job = Some(titled("Job"));
        let opened = Some(titled("my-oval"));
        let editor = PlanesOwner::Editor { generation: 3 };
        let job_view = PlanesOwner::Job { job_id: 5 };
        let cases = [
            (
                PlanesOwner::Catalogue { entry_id: 7 },
                &job,
                &opened,
                titled("Library"),
            ),
            (
                PlanesOwner::Catalogue { entry_id: 8 },
                &job,
                &opened,
                untitled.clone(),
            ),
            (job_view, &job, &opened, titled("Job")),
            (job_view, &None, &opened, untitled.clone()),
            (editor, &job, &opened, titled("my-oval")),
            (editor, &job, &None, untitled.clone()),
            (PlanesOwner::Builtin, &job, &opened, untitled),
        ];
        for (owner, job, opened, expected) in cases {
            let calls = Cell::new(0);
            let names = names_for(owner, (7, titled("Library")), job.clone(), || {
                calls.set(calls.get() + 1);
                opened.clone()
            });
            assert_eq!(names, expected, "{owner:?}");
            let asked = i32::from(matches!(owner, PlanesOwner::Editor { .. }));
            assert_eq!(calls.get(), asked, "{owner:?}");
        }
    }
}
