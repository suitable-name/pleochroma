use crate::renderer::shader_validation_tests::module_cache::validated;

use super::{
    BIND_FIRED, BIND_PARAMS, BIND_PIXELS, BIND_TILE_OFFSETS, BIND_WORDS, GpuFrameError,
    GpuPhaseBParams, checked_fired_count, completion::completion_source_for, fire_limited_pixels,
};
use crate::{
    optics::tables::OPTICS_TABLES_BINDING,
    renderer::gpu::path_cache::{
        COMPLETE_BINDINGS, COMPLETE_ENTRY, COMPLETE_STORAGE_BUFFERS, COMPLETE_UNIFORM_BUFFERS,
        PHASE_B_BINDINGS, completion_variant,
    },
};

/// The bindings an entry point reaches, sorted, and its storage and uniform global counts.
fn reached(source: &str, entry: &str) -> (Vec<u32>, u32, u32) {
    let (module, info) = &*validated(entry, source);
    let index = module
        .entry_points
        .iter()
        .position(|e| e.name == entry)
        .expect("entry point exists");
    let uses = info.get_entry_point(index);
    let mut bindings = Vec::new();
    let (mut storage, mut uniform) = (0_u32, 0_u32);
    for (handle, var) in module.global_variables.iter() {
        if uses[handle].is_empty() {
            continue;
        }
        match var.space {
            naga::AddressSpace::Storage { .. } => storage += 1,
            naga::AddressSpace::Uniform => uniform += 1,
            _ => {}
        }
        if let Some(binding) = var.binding.as_ref() {
            bindings.push(binding.binding);
        }
    }
    bindings.sort_unstable();
    (bindings, storage, uniform)
}

#[test]
fn the_completion_unit_of_a_table_class_validates_and_binds_the_tables() {
    let base = super::super::tables_source::megakernel_tables_source()
        .expect("the shipped unit has a table variant");
    let unit = completion_variant(base).expect("the table base builds");
    let (bindings, storage, uniform) = reached(&unit, COMPLETE_ENTRY);
    let mut expected = COMPLETE_BINDINGS.to_vec();
    expected.push(OPTICS_TABLES_BINDING);
    expected.sort_unstable();
    assert_eq!(bindings, expected);
    assert_eq!(storage, COMPLETE_STORAGE_BUFFERS + 1);
    assert_eq!(uniform, COMPLETE_UNIFORM_BUFFERS);
}

#[test]
fn the_completion_source_of_a_class_follows_its_table_bit() {
    use super::super::material_class;
    let plain = completion_source_for(material_class::ISOTROPIC).expect("plain base builds");
    let tables = completion_source_for(material_class::ISOTROPIC | material_class::OPTICS_TABLES)
        .expect("table base builds");
    assert!(!plain.contains("fn ot_reach()"));
    assert!(tables.contains("fn ot_reach()"));
    assert!(plain.contains("fn pcc_finalize("));
    assert!(tables.contains("fn pcc_finalize("));
}

#[test]
fn the_own_bindings_are_the_ones_the_kernel_declares() {
    for binding in [
        BIND_WORDS,
        BIND_TILE_OFFSETS,
        BIND_PIXELS,
        BIND_PARAMS,
        BIND_FIRED,
    ] {
        assert!(PHASE_B_BINDINGS.contains(&binding));
    }
    assert_eq!(
        [
            BIND_WORDS,
            BIND_TILE_OFFSETS,
            BIND_PIXELS,
            BIND_PARAMS,
            BIND_FIRED
        ],
        [180, 181, 182, 183, 184]
    );
}

#[test]
fn the_pass_parameters_are_32_bytes() {
    assert_eq!(size_of::<GpuPhaseBParams>(), 32);
}

#[test]
fn a_chunk_is_cut_to_the_pixels_whose_samples_fit_the_fired_list() {
    // Fewer entries than samples of one pixel: still one pixel.
    assert_eq!(fire_limited_pixels(1000, 3, 8), 1);
    assert_eq!(fire_limited_pixels(1000, 0, 8), 1);
    // Floor division: 100 entries hold 12 pixels of 8 samples.
    assert_eq!(fire_limited_pixels(1000, 100, 8), 12);
    // A list larger than the chunk needs does not clamp it.
    assert_eq!(fire_limited_pixels(50, 1_000_000, 8), 50);
    assert_eq!(fire_limited_pixels(12, 100, 8), 12);
}

/// The declaration that owns the completion contract.
const COMPLETION_ITEM: &str = "completed_on_gpu: bool,";

/// What its doc block says: who assigns the flag, and who reads it.
const COMPLETION_CONTRACT: &str = "Every turn assigns it before its first chunk; that turn's \
     chunk cap, completion pass and fired readback read it.";

/// Checks the completion contract of the `cached_pass.rs` text `source`.
fn completion_contract(source: &str) -> Result<(), String> {
    let doc = pleochroma_rules::doc_block(source, COMPLETION_ITEM).unwrap_or_default();
    if doc.contains(COMPLETION_CONTRACT) {
        Ok(())
    } else {
        Err(format!(
            "`completed_on_gpu` must say on its own declaration: {COMPLETION_CONTRACT} It says: {doc}"
        ))
    }
}

/// The completion contract sits on the flag's own declaration and
/// names what the pass does with it: one assignment per turn before the chunk loop, read by the
/// chunk cap, the completion pass and the fired readback. Deleting the explanation, moving it to
/// the field above or reversing it fails with a message naming `completed_on_gpu`.
#[test]
fn the_completion_contract_sits_on_the_flag_it_describes() {
    let source = include_str!("../cached_pass.rs");
    let submit = include_str!("submit.rs");
    assert_eq!(completion_contract(source), Ok(()));

    // The roles the sentence names are the ones in the code.
    let body = &source[source
        .find("fn accumulate_cached_slab_body(")
        .expect("the turn")..];
    let assigned = body.find("progress.completed_on_gpu =").expect("assigned");
    let chunks = body
        .find("self.run_cached_chunks(")
        .expect("the chunk loop");
    assert!(assigned < chunks, "assigned before the turn's first chunk");
    assert_eq!(source.matches("progress.completed_on_gpu =").count(), 1);
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (pass, submit) = (flat(source), flat(submit));
    assert!(pass.contains("if progress.completed_on_gpu { self.fired_entry_limit()"));
    assert!(submit.contains("if progress.completed_on_gpu { self.submit_completion("));
    assert!(
        submit.contains("if job.fire && !progress.completed_on_gpu { self.read_fired(progress)?;")
    );

    // The controls: the same words anywhere else, or other words here, are not the contract.
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with(COMPLETION_ITEM))
        .expect("the declaration");
    let first = at
        - lines[..at]
            .iter()
            .rev()
            .take_while(|line| line.trim_start().starts_with("///"))
            .count();
    let deleted = [&lines[..first], &lines[at..]].concat().join("\n");
    let neighbor = lines[..first]
        .iter()
        .rposition(|line| line.trim_start().starts_with("pub(crate) fired:"))
        .expect("the field above");
    let moved = [
        &lines[..neighbor],
        &lines[first..at],
        &lines[neighbor..first],
        &lines[at..],
    ]
    .concat()
    .join("\n");
    let reversed = source.replace("Every turn assigns it", "Only the first turn assigns it");
    for (what, changed) in [
        ("deleted", deleted),
        ("moved", moved),
        ("reversed", reversed),
    ] {
        let error = completion_contract(&changed).expect_err(what);
        assert!(error.contains("`completed_on_gpu`"), "{what}: {error}");
    }
}

#[test]
fn a_fired_count_over_the_capacity_is_refused() {
    assert!(matches!(checked_fired_count(0, 16), Ok(0)));
    assert!(matches!(checked_fired_count(16, 16), Ok(16)));
    assert!(matches!(
        checked_fired_count(17, 16),
        Err(GpuFrameError::LivePassUnavailable(_))
    ));
}
