//! A design from this library takes the library's material of that name, using any embedded
//! data only when the library lacks it. Files and remote designs carry their own material
//! data under a separate selection name.

use crate::{
    MainWindow, PhysicscolorModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::state::{EmbeddedMaterial, fresh_design_uuid},
        optics::{physics_state::PHYSICS_COLOR_UI, physics_ui::keep_pending_recipe},
    },
};
use pleochroma::render_setup::find_material;
use pleochroma::optics::{
    chromophore::ChromophoreCatalogue, fluorescence::Fluorescence, materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design,
    material::ColorMode,
    native::{
        CustomMaterialSnapshot, MaterialResolution, SnapshotColor, snapshot_color,
        try_gem_material_from_custom_snapshot_keeping_recipe,
    },
};
use pleochroma_editor::embedded_material::{
    RestoredEmbedded, apply_snapshot_pattern, relative_pattern_zones, restore_embedded,
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// The data a library design's file carries, when the library has no material of that name.
#[must_use]
pub(in crate::gui::editor) fn data_the_library_lacks(
    custom: &[GemMaterial],
    name: Option<&str>,
    data: Option<CustomMaterialSnapshot>,
) -> Option<CustomMaterialSnapshot> {
    data.filter(|_| name.is_none_or(|name| find_material(custom, name).is_none()))
}

/// Selects the material data to restore for a local library row or an external design.
#[must_use]
pub(in crate::gui::editor) fn data_to_restore(
    source_entry_id: Option<i64>,
    custom: &[GemMaterial],
    name: Option<&str>,
    data: Option<CustomMaterialSnapshot>,
) -> Option<CustomMaterialSnapshot> {
    if source_entry_id.is_some() {
        super::super::data_the_library_lacks(custom, name, data)
    } else {
        data
    }
}

pub(in crate::gui::editor) fn restore_custom_material(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &mut Design,
    snapshot: Option<CustomMaterialSnapshot>,
    resolution: MaterialResolution,
) -> (Option<EmbeddedMaterial>, Option<String>, bool) {
    let restored = restore_material_without_window(
        render_ctx,
        design,
        snapshot,
        resolution,
        PHYSICS_COLOR_UI,
    );
    if let Some(name) = &restored.color_conflict {
        ui.global::<PhysicscolorModel>()
            .set_color_conflict_name(name.as_str().into());
    }
    (restored.embedded, restored.note, restored.problem)
}

/// What [`restore_material_without_window`] gives back.
pub(in crate::gui::editor) struct RestoredMaterial {
    /// The embedded material the document carries from now on.
    pub(in crate::gui::editor) embedded: Option<EmbeddedMaterial>,
    /// The sentence for the load toast.
    pub(in crate::gui::editor) note: Option<String>,
    /// Whether the toast is a warning.
    pub(in crate::gui::editor) problem: bool,
    /// The material whose color was changed after its recipe was saved (the dialog names it).
    pub(in crate::gui::editor) color_conflict: Option<String>,
}

impl RestoredMaterial {
    /// The note, when there is something the cutter has to be warned of: a problem or a color
    /// changed after its recipe was saved. Using the file's own material is not one.
    #[must_use]
    pub(in crate::gui::editor) fn warning(&self) -> Option<&str> {
        self.note
            .as_deref()
            .filter(|_| self.problem || self.color_conflict.is_some())
    }
}

/// [`restore_custom_material`] without the window: everything that happens in the render context
/// and the design, and the one name the window is told about. `can_ask` says whether this
/// build can ask which color stays (see [`install_restored`]).
pub(in crate::gui::editor) fn restore_material_without_window(
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &mut Design,
    snapshot: Option<CustomMaterialSnapshot>,
    resolution: MaterialResolution,
    can_ask: bool,
) -> RestoredMaterial {
    let (Some(snapshot), Some(native_name)) = (snapshot, design.material.name.clone()) else {
        let unresolved = matches!(resolution, MaterialResolution::Unresolved);
        return RestoredMaterial {
            embedded: None,
            note: unresolved.then(|| format!(" {resolution}")),
            problem: unresolved,
            color_conflict: None,
        };
    };
    let mut ctx = RenderContext::lock(render_ctx);
    let restored = restore_embedded(
        native_name,
        snapshot,
        &ctx.custom_materials,
        design.girdle_diameter_mm,
        fresh_design_uuid,
    );
    // The identity is reserved even when today's build cannot use the optical data: a Save
    // preserves it and an explicit local selection changes identity.
    design.material.name = Some(restored.embedded.selection_name.clone());
    let material = install_restored(&mut ctx, design.girdle_diameter_mm, restored, can_ask);
    drop(ctx);
    material
}

/// Installs `restored`, the material of a design of width `width_mm`, into `ctx`. With
/// `can_ask`, a color that was changed after its recipe was saved stays as it is and is named
/// for the dialog to ask about; without it, the recipe's color is kept and the note says that
/// Save keeps only that one.
///
/// Data this build cannot use leaves `ctx` alone and is answered as a problem.
pub(in crate::gui::editor) fn install_restored(
    ctx: &mut RenderContext,
    width_mm: Option<f64>,
    restored: RestoredEmbedded,
    can_ask: bool,
) -> RestoredMaterial {
    let mut notice = format!(" {}", restored.note());
    let RestoredEmbedded {
        mut embedded,
        optics,
        pattern_note,
    } = restored;
    let name = embedded.selection_name.clone();
    let Ok(gem) = optics else {
        return RestoredMaterial {
            embedded: Some(embedded),
            note: Some(notice),
            problem: true,
            color_conflict: None,
        };
    };
    Arc::make_mut(&mut ctx.custom_materials).push(gem);

    let snapshot = Arc::clone(&embedded.snapshot);
    // Not sized here: the context still has the width of the design before. The material was
    // built at its own design's width, and the refresh that follows an opening sizes the list.
    if pattern_note.is_none() {
        ctx.relative_zones
            .set(&name, relative_pattern_zones(&snapshot));
    }
    let color = snapshot_color(&snapshot);
    let edited_elsewhere = matches!(color, SnapshotColor::EditedElsewhere(_));
    install_color_state(ctx, &name, &snapshot, &color, |gem| {
        apply_snapshot_pattern(gem, &snapshot, width_mm)
    });
    if edited_elsewhere && !can_ask {
        keep_pending_recipe(ctx);
    }

    let color_conflict = (edited_elsewhere && can_ask).then_some(name);
    if edited_elsewhere {
        let what_now = if can_ask {
            "Choose which one to keep."
        } else {
            "The stone shows the recipe's color, and Save keeps only that one."
        };
        notice = format!(
            "{notice} The color of '{}' was changed after its recipe was saved. {what_now}",
            embedded.native_name
        );
    }
    if edited_elsewhere && !can_ask {
        embedded.resolve_color_conflict(true);
    }
    RestoredMaterial {
        embedded: Some(embedded),
        note: Some(notice),
        problem: pattern_note.is_some() || (edited_elsewhere && !can_ask),
        color_conflict,
    }
}

fn install_color_state(
    ctx: &mut RenderContext,
    name: &str,
    snapshot: &CustomMaterialSnapshot,
    color: &SnapshotColor,
    apply_pattern: impl Fn(GemMaterial) -> (GemMaterial, Option<&'static str>),
) {
    ctx.set_custom_material_physics(name, matches!(color, SnapshotColor::Physics(_)));
    let catalogue = ChromophoreCatalogue::global();
    let glow = |mode: &ColorMode| mode.fluorescence(catalogue);
    ctx.set_custom_material_fluorescence(
        name,
        match color {
            SnapshotColor::Physics(mode) => glow(mode),
            _ => Fluorescence::new(Vec::new()),
        },
    );
    ctx.pending_color_choice = match color {
        SnapshotColor::EditedElsewhere(mode) => {
            try_gem_material_from_custom_snapshot_keeping_recipe(name, snapshot)
                .ok()
                .map(|kept| (name.to_string(), apply_pattern(kept).0, glow(mode)))
        }
        _ => None,
    };
}

pub(in crate::gui::editor) fn remove_embedded_material(
    render_ctx: &Arc<Mutex<RenderContext>>,
    name: Option<&str>,
) {
    let Some(name) = name else {
        return;
    };
    let mut ctx = RenderContext::lock(render_ctx);
    Arc::make_mut(&mut ctx.custom_materials).retain(|entry| entry.name != name);
    ctx.relative_zones.set(name, None);
    ctx.set_custom_material_physics(name, false);
    ctx.set_custom_material_fluorescence(name, Fluorescence::new(Vec::new()));
    if ctx
        .pending_color_choice
        .as_ref()
        .is_some_and(|(active, _, _)| active == name)
    {
        ctx.pending_color_choice = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::material_zones::size_relative_materials;
    use pleochroma::optics::zoning::ZoneShape;

    /// The Open half: a native file with an embedded custom material,
    /// restored into an empty catalogue, keeps the file's snapshot as the document's embedded
    /// material (no vault row exists), and a Save of that document writes the same optics back.
    /// `restore_material_without_window` is the code `restore_custom_material` runs.
    #[test]
    fn an_embedded_material_restores_on_an_empty_catalogue_and_saves_back_identically() {
        use crate::gui::editor::{
            native_io::{
                catalogue::DesignRow,
                save_worker::{SavePrepInput, prepare_native_save},
            },
            state::EditorState,
        };
        use pleochroma_cut_core::{
            ConstraintTier, PreformSpec, ScheduleMeta, native::design_from_str,
        };
        use pleochroma_vault::db::sqlite::Database;

        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut editor = EditorState::fresh();
        editor.design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        editor.design.material.name = Some("Shared Material".to_owned());
        let snapshot = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");

        let restored = restore_material_without_window(
            &render_ctx,
            &mut editor.design,
            Some(snapshot.clone()),
            MaterialResolution::NoneSelected,
            false,
        );
        let embedded = restored
            .embedded
            .expect("the snapshot is kept as the embedded material");
        assert_eq!(*embedded.snapshot, snapshot);
        assert_eq!(embedded.native_name, "Shared Material");
        assert_eq!(
            editor.design.material.name.as_deref(),
            Some(embedded.selection_name.as_str()),
            "the design selects the embedded identity"
        );
        // What `apply_loaded_design` (Load Selected) and `open_design_file` do with it.
        editor.file_extras = editor.file_extras.with_embedded_material(Some(embedded));

        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("empty vault"),
        ));
        let custom_materials = RenderContext::lock(&render_ctx).custom_materials.clone();
        let prepared = prepare_native_save(SavePrepInput {
            design: editor.design.clone(),
            solved: None,
            placeholder_note: None,
            db,
            row: DesignRow::None,
            file_extras: editor.file_extras_for_write(),
            original_asc_text: None,
            printed_proportions: None,
            history_entries: Vec::new(),
            custom_materials,
        })
        .expect("a save without any vault row");
        let reopened = design_from_str(&prepared.design_text).expect("reopen without a vault");
        assert_eq!(
            reopened.design.material.name.as_deref(),
            Some("Shared Material")
        );
        assert_eq!(reopened.restorable_custom_material, Some(snapshot));
    }

    #[test]
    fn a_library_design_opens_in_the_librarys_material_of_that_name() {
        use pleochroma_cut_core::PreformSpec;

        let data = CustomMaterialSnapshot::new(1.70, 0.02, 0.0, None, "Cubic", "Isotropic");
        let held = [GemMaterial::new_custom("Trace Probe", 1.80, 0.02, 0.0, [0.0; 3])];
        let saved = || Some(data.clone());
        assert_eq!(data_the_library_lacks(&held, Some("trace probe"), saved()), None);
        assert_eq!(data_the_library_lacks(&held, Some("Other"), saved()), saved());
        assert_eq!(data_the_library_lacks(&held, None, saved()), saved());
        assert_eq!(data_the_library_lacks(&held, Some("Trace Probe"), None), None);
        assert_eq!(data_the_library_lacks(&[], Some("Ruby"), saved()), None);
        assert_eq!(data_to_restore(None, &held, Some("Trace Probe"), saved()), saved());
        assert_eq!(data_to_restore(Some(3), &held, Some("Trace Probe"), saved()), None);

        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(Vec::from(held.clone())),
            ..RenderContext::default()
        }));
        let mut design = Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54);
        design.material.name = Some("Trace Probe".to_owned());
        let restored = restore_material_without_window(
            &ctx, &mut design, data_the_library_lacks(&held, Some("Trace Probe"), saved()),
            MaterialResolution::NoneSelected, false,
        );
        assert!(restored.embedded.is_none());
        assert_eq!(design.material.name.as_deref(), Some("Trace Probe"));
        let material = RenderContext::custom_catalog(&ctx);
        assert_eq!(material.as_slice(), &held);
        assert!((material[0].dispersion.n_d() - 1.80).abs() < 0.0001);

        design.material.name = Some("Other".to_owned());
        let restored = restore_material_without_window(
            &ctx, &mut design, data_the_library_lacks(&held, Some("Other"), saved()),
            MaterialResolution::NoneSelected, false,
        );
        assert!(restored.embedded.is_some());
        assert_eq!(design.material.name.as_deref(), Some("Other (from design file)"));
        let catalog = RenderContext::custom_catalog(&ctx);
        assert_eq!(catalog.len(), 2);
        let other = find_material(&catalog, "Other (from design file)").expect("embedded material");
        assert!((other.dispersion.n_d() - 1.70).abs() < 0.0001);
    }

    #[test]
    fn installing_data_this_build_cannot_use_keeps_the_identity() {
        let mut ctx = RenderContext {
            pending_color_choice: Some((
                "Other".to_owned(),
                GemMaterial::sapphire(),
                Fluorescence::new(Vec::new()),
            )),
            ..RenderContext::default()
        };
        let restored = restore_embedded(
            "Broken Material".to_owned(),
            CustomMaterialSnapshot::new(1.5, 0.017, -0.9, None, "Trigonal", "UniaxialNegative"),
            &ctx.custom_materials,
            None,
            fresh_design_uuid,
        );

        let installed = install_restored(&mut ctx, None, restored, true);

        assert!(installed.embedded.is_some());
        assert!(installed.problem);
        let note = installed.note.as_deref().expect("the cutter is told");
        assert!(note.contains("could not be restored"), "{note}");
        assert!(ctx.custom_materials.is_empty());
        assert!(
            ctx.pending_color_choice
                .as_ref()
                .is_some_and(|(name, _, _)| name == "Other")
        );
    }

    /// A file material with a Watermelon pattern, sized for the stone (`relative`) or fixed
    /// for a stone 7 mm wide.
    fn melon(relative: bool) -> CustomMaterialSnapshot {
        use pleochroma_cut_core::material::{
            encode_pattern,
            pattern::{PatternAxis, TemplateId, template},
        };

        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
        }
        pattern.relative_to_stone = true;
        if !relative {
            pattern = pattern.to_fixed_mm(7.0).expect("a fixed pattern");
        }
        CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic")
            .with_pattern(Some(encode_pattern(&pattern).expect("encodes")))
    }

    /// The radius of the core of the listed material `name`.
    fn core_radius(ctx: &Arc<Mutex<RenderContext>>, name: &str) -> f64 {
        let catalog = RenderContext::custom_catalog(ctx);
        let material = find_material(&catalog, name).expect("listed");
        let zoning = material.zoning.as_ref().expect("zones");
        let ZoneShape::CoaxialPrism { r_out, .. } = zoning.zones[0].shape else {
            panic!("the core is a prism");
        };
        r_out
    }

    /// A design 7 mm wide that names the material "Melon".
    fn melon_design() -> Design {
        let mut design = Design::fresh(
            pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            96,
            8,
            1.54,
        );
        design.girdle_diameter_mm = Some(7.0);
        design.material.name = Some("Melon".to_owned());
        design
    }

    #[test]
    fn a_pattern_from_the_design_file_follows_a_new_girdle_width() {
        for relative in [true, false] {
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let mut design = melon_design();
            restore_material_without_window(
                &ctx,
                &mut design,
                Some(melon(relative)),
                MaterialResolution::NoneSelected,
                false,
            );
            let name = design.material.name.clone().expect("a selection name");
            let at_seven = core_radius(&ctx, &name);
            {
                let mut held = RenderContext::lock(&ctx);
                held.stone_width_mm = 14.0;
                size_relative_materials(&mut held);
                assert_eq!(held.relative_zones.iter().count(), usize::from(relative));
            }
            let factor: f64 = if relative { 2.0 } else { 1.0 };
            let at_fourteen = core_radius(&ctx, &name);
            assert!(
                factor.mul_add(-at_seven, at_fourteen).abs() < 1e-6,
                "{relative}: {at_seven} -> {at_fourteen}"
            );

            remove_embedded_material(&ctx, None);
            assert_eq!(
                RenderContext::lock(&ctx).relative_zones.iter().count(),
                usize::from(relative)
            );
            remove_embedded_material(&ctx, Some(&name));
            assert_eq!(RenderContext::lock(&ctx).relative_zones.iter().count(), 0);
            assert!(find_material(&RenderContext::custom_catalog(&ctx), &name).is_none());
        }
    }

    #[test]
    fn a_pattern_this_build_cannot_use_registers_nothing() {
        let unreadable = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic")
            .with_pattern(Some("not a pattern".to_owned()));
        let unusable =
            CustomMaterialSnapshot::new(1.5, 0.017, -0.9, None, "Trigonal", "UniaxialNegative");
        for snapshot in [unreadable, unusable] {
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let restored = restore_material_without_window(
                &ctx,
                &mut melon_design(),
                Some(snapshot),
                MaterialResolution::NoneSelected,
                false,
            );
            assert!(restored.problem);
            assert_eq!(RenderContext::lock(&ctx).relative_zones.iter().count(), 0);
        }
    }

    /// The recipe material of `physics_color_tests` as a design file's data, with its color
    /// changed afterwards when `changed`.
    fn recipe_snapshot(changed: bool) -> CustomMaterialSnapshot {
        use crate::gui::editor::{
            native_io::{
                physics_color_tests::{db_with, design, ruby_mode},
                save_helpers::custom_material_snapshot_for_save,
            },
            state::DesignFileExtras,
        };
        let snapshot = custom_material_snapshot_for_save(
            &design(),
            &DesignFileExtras::default(),
            &db_with(&ruby_mode()),
        )
        .expect("the color is storable")
        .expect("snapshot");
        if changed {
            snapshot.with_body_color(Some([0.1, 0.2, 2.5]))
        } else {
            snapshot
        }
    }

    /// Restores `snapshot` into an empty catalogue for the design that names the recipe
    /// material.
    fn restore_recipe(
        snapshot: Option<CustomMaterialSnapshot>,
        resolution: MaterialResolution,
        can_ask: bool,
    ) -> (Design, RestoredMaterial) {
        let mut design = crate::gui::editor::native_io::physics_color_tests::design();
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let restored =
            restore_material_without_window(&ctx, &mut design, snapshot, resolution, can_ask);
        (design, restored)
    }

    #[test]
    fn a_changed_color_is_told_in_the_build_that_cannot_ask() {
        let (_, restored) = restore_recipe(
            Some(recipe_snapshot(true)),
            MaterialResolution::NoneSelected,
            false,
        );
        let note = restored.note.as_deref().expect("the cutter is told");
        assert!(
            note.ends_with(
                " The color of 'Physics Ruby' was changed after its recipe was saved. The stone \
                 shows the recipe's color, and Save keeps only that one."
            ),
            "{note}"
        );
        assert!(restored.problem);
        assert!(restored.color_conflict.is_none());
        let embedded = restored.embedded.expect("embedded");
        assert!(matches!(
            snapshot_color(&embedded.snapshot),
            SnapshotColor::Physics(_)
        ));
    }

    #[test]
    fn the_build_that_asks_names_the_material() {
        use crate::gui::editor::{
            native_io::{
                physics_color_tests::{db_with, ruby_mode},
                save_helpers::custom_material_snapshot_for_save,
            },
            state::DesignFileExtras,
        };
        let (design, restored) = restore_recipe(
            Some(recipe_snapshot(true)),
            MaterialResolution::NoneSelected,
            true,
        );
        let note = restored.note.as_deref().expect("the cutter is told");
        assert!(
            note.ends_with(
                " The color of 'Physics Ruby' was changed after its recipe was saved. Choose \
                 which one to keep."
            ),
            "{note}"
        );
        assert!(!restored.problem);
        let embedded = restored.embedded.expect("embedded");
        assert_eq!(restored.color_conflict.as_ref(), Some(&embedded.selection_name));
        assert!(matches!(
            snapshot_color(&embedded.snapshot),
            SnapshotColor::EditedElsewhere(_)
        ));
        let extras = DesignFileExtras::default().with_embedded_material(Some(embedded));
        assert_eq!(
            custom_material_snapshot_for_save(&design, &extras, &db_with(&ruby_mode())),
            Err("Choose which saved color to keep for 'Physics Ruby' before saving.".to_owned())
        );
    }

    #[test]
    fn an_unchanged_color_brings_no_note_in_either_build() {
        for can_ask in [false, true] {
            let (_, restored) = restore_recipe(
                Some(recipe_snapshot(false)),
                MaterialResolution::NoneSelected,
                can_ask,
            );
            let note = restored.note.as_deref().expect("the material is named");
            assert!(!note.contains("recipe"), "{note}");
            assert!(!restored.problem);
            assert!(restored.color_conflict.is_none());
        }
        let (_, none) = restore_recipe(None, MaterialResolution::NoneSelected, false);
        assert_eq!((none.note, none.problem), (None, false));
        let (_, unresolved) = restore_recipe(None, MaterialResolution::Unresolved, false);
        assert!(unresolved.note.is_some() && unresolved.problem);
        let unusable =
            CustomMaterialSnapshot::new(1.5, 0.017, -0.9, None, "Trigonal", "UniaxialNegative");
        let (_, broken) = restore_recipe(Some(unusable), MaterialResolution::NoneSelected, false);
        assert!(broken.note.is_some() && broken.problem);
    }

    #[test]
    fn a_material_note_is_added_only_when_something_is_wrong() {
        let note = " 'A' uses the embedded material from this file.";
        let made = |problem: bool, conflict: Option<&str>, note: Option<&str>| RestoredMaterial {
            embedded: None,
            note: note.map(str::to_owned),
            problem,
            color_conflict: conflict.map(str::to_owned),
        };
        assert_eq!(made(false, None, Some(note)).warning(), None);
        assert_eq!(made(true, None, Some(note)).warning(), Some(note));
        assert_eq!(made(false, Some("A"), Some(note)).warning(), Some(note));
        assert_eq!(made(true, None, None).warning(), None);
    }

    /// Fails if Save refuses a document whose material data this build cannot use, or writes
    /// it changed or under the selection name. The data is a birefringence that puts an index
    /// below 1: a file cannot hold a NaN index at all (writer and loader both refuse it), and
    /// an unreadable color recipe only costs a note, so this is the unusable case that reaches
    /// a Save.
    #[test]
    fn data_this_build_cannot_use_is_saved_unchanged_under_the_native_name() {
        use crate::gui::editor::{
            native_io::{
                catalogue::DesignRow,
                save_worker::{SavePrepInput, prepare_native_save},
            },
            state::EditorState,
        };
        use pleochroma_cut_core::{
            ConstraintTier, PreformSpec, ScheduleMeta, native::design_from_str,
        };
        use pleochroma_vault::db::sqlite::Database;

        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut editor = EditorState::fresh();
        editor.design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        editor.design.material.name = Some("Broken Material".to_owned());
        let snapshot =
            CustomMaterialSnapshot::new(1.5, 0.017, -0.9, None, "Trigonal", "UniaxialNegative");

        let restored = restore_material_without_window(
            &render_ctx,
            &mut editor.design,
            Some(snapshot.clone()),
            MaterialResolution::NoneSelected,
            false,
        );
        assert!(restored.problem, "the data cannot be used");
        editor.file_extras = editor.file_extras.with_embedded_material(restored.embedded);

        let prepared = prepare_native_save(SavePrepInput {
            design: editor.design.clone(),
            solved: None,
            placeholder_note: None,
            db: Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("empty vault"),
            )),
            row: DesignRow::None,
            file_extras: editor.file_extras_for_write(),
            original_asc_text: None,
            printed_proportions: None,
            history_entries: Vec::new(),
            custom_materials: RenderContext::lock(&render_ctx).custom_materials.clone(),
        })
        .expect("Save keeps the data");
        let scheduled = editor.design.meta.refractive_index;
        let note = prepared.material_note.as_deref().expect("the save says so");
        assert!(
            note.contains(&format!("index {scheduled:.3}, the one recorded in the design")),
            "{note}"
        );
        assert!(note.contains("'Broken Material'"), "{note}");
        let stated = prepared
            .asc
            .asc_text
            .lines()
            .find(|line| line.starts_with("I "))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<f64>().ok())
            .expect("an index line");
        assert!((stated - scheduled).abs() < 1e-3, "{stated}");
        let reopened = design_from_str(&prepared.design_text).expect("reopens");
        assert_eq!(
            reopened.design.material.name.as_deref(),
            Some("Broken Material")
        );
        assert_eq!(reopened.restorable_custom_material, Some(snapshot));
    }
}
