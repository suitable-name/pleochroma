//! Shader sources of the adaptive (live-tile) passes.
//!
//! An adaptive pass traces only the pixels of the live tiles. The transport kernels already
//! draw every ray from `(pixel, sample)` alone, and they get the pixel from ONE line of
//! `transport_generate_ray` (`transport_bounce/09_finalize_and_ray_gen.wgsl`):
//! `idx / camera.num_samples + params.pixel_offset`. A live pass therefore compiles the
//! UNCHANGED unit with that line replaced by a lookup in a storage array of real pixel
//! indices ([`LIVE_PIXELS_BINDING`]): the dispatch then covers the "virtual pixels" `0..n` of
//! the live list, every kernel that calls `transport_generate_ray` (the megakernel's
//! `transport_main`, the event wavefront's `ew_generate`) draws the same stratified jitter,
//! wavelengths and seeds it would for that real pixel in an ordinary pass, and nothing else
//! in the unit changes.
//!
//! The variant is built from the shipped source text at run time, so the generated units, their
//! hashes and the pipelines of ordinary passes stay byte-identical (guide section 2.3: off
//! means identical). [`live_variant`] refuses a source whose lookup line moved, and the tests
//! below fail on that, so a drift cannot silently turn the live pass into a plain one.

use std::sync::OnceLock;

use super::SHADER_SRC;

/// `@binding` of the live pixel list (`array<u32>`, real pixel indices) in a live variant.
///
/// No shader unit of the shipped sources uses this binding.
pub const LIVE_PIXELS_BINDING: u32 = 140;

/// The pixel lookup line of `transport_generate_ray`, exactly as shipped.
const PIXEL_LOOKUP: &str = "let pixel = idx / camera.num_samples + params.pixel_offset;";

/// The same line reading the real pixel from the live list.
const LIVE_PIXEL_LOOKUP: &str =
    "let pixel = live_pixels[idx / camera.num_samples + params.pixel_offset];";

/// The declaration appended to a live variant (WGSL module scope is order-independent).
fn live_pixels_decl() -> String {
    format!(
        "\n// Adaptive pass: the real pixel index of every live \"virtual\" pixel.\n@group(0) \
         @binding({LIVE_PIXELS_BINDING}) var<storage, read> live_pixels: array<u32>;\n"
    )
}

/// `reduce_xyz_live.wgsl`: the per-pixel sample sum plus the odd-sample half-buffer sum.
pub const LIVE_REDUCE_SHADER_SRC: &str = include_str!("../../shaders/reduce_xyz_live.wgsl");

/// The entry point of [`LIVE_REDUCE_SHADER_SRC`].
pub const LIVE_REDUCE_ENTRY: &str = "reduce_xyz_live_main";

/// `source` with its pixel lookup replaced by the live-list lookup and the list's binding
/// declared, or `None` when `source` does not hold the lookup line exactly once.
#[must_use]
pub fn live_variant(source: &str) -> Option<String> {
    if source.matches(PIXEL_LOOKUP).count() != 1 {
        return None;
    }
    let mut text = source.replacen(PIXEL_LOOKUP, LIVE_PIXEL_LOOKUP, 1);
    text.push_str(&live_pixels_decl());
    Some(text)
}

/// The megakernel unit's live variant (`transport_main` over the live list), built once.
///
/// `None` only if the shipped unit no longer holds the lookup line, which
/// `the_shipped_units_hold_the_pixel_lookup_exactly_once` rejects.
#[must_use]
pub fn megakernel_live_source() -> Option<&'static str> {
    static SOURCE: OnceLock<Option<String>> = OnceLock::new();
    SOURCE.get_or_init(|| live_variant(SHADER_SRC)).as_deref()
}

/// The `ew_generate` unit's live variant of the event wavefront, built once.
#[must_use]
pub fn event_wavefront_live_generate_source() -> Option<&'static str> {
    static SOURCE: OnceLock<Option<String>> = OnceLock::new();
    SOURCE
        .get_or_init(|| {
            live_variant(crate::renderer::gpu::event_wavefront::EwKernel::Generate.source())
        })
        .as_deref()
}

#[cfg(test)]
mod tests {

    use super::{
        LIVE_PIXEL_LOOKUP, LIVE_PIXELS_BINDING, LIVE_REDUCE_ENTRY, LIVE_REDUCE_SHADER_SRC,
        PIXEL_LOOKUP, event_wavefront_live_generate_source, live_pixels_decl, live_variant,
        megakernel_live_source,
    };
    use crate::renderer::{
        gpu::{
            event_wavefront::EwKernel,
            frame::{GpuReduceLiveParams, SHADER_SRC},
        },
        shader_validation_tests::module_cache::validated,
    };

    #[test]
    fn the_shipped_units_hold_the_pixel_lookup_exactly_once() {
        assert_eq!(SHADER_SRC.matches(PIXEL_LOOKUP).count(), 1);
        assert_eq!(EwKernel::Generate.source().matches(PIXEL_LOOKUP).count(), 1);
        assert!(megakernel_live_source().is_some());
        assert!(event_wavefront_live_generate_source().is_some());
    }

    #[test]
    fn a_source_without_exactly_one_lookup_has_no_live_variant() {
        assert!(live_variant("fn nothing() {}").is_none());
        let twice = format!("{PIXEL_LOOKUP}\n{PIXEL_LOOKUP}");
        assert!(live_variant(&twice).is_none());
    }

    /// The declaration of the live list takes its binding from [`LIVE_PIXELS_BINDING`],
    /// the one literal, so the declaration and the bindings that fill it cannot drift apart.
    #[test]
    fn the_live_declaration_uses_the_published_binding_constant() {
        let decl = live_pixels_decl();
        assert!(
            decl.contains(&format!(
                "@binding({LIVE_PIXELS_BINDING}) var<storage, read> live_pixels"
            )),
            "{decl}"
        );
    }

    #[test]
    fn the_live_variant_changes_only_the_lookup_and_adds_the_list() {
        let live = megakernel_live_source().expect("the megakernel unit holds the lookup");
        assert!(live.contains(LIVE_PIXEL_LOOKUP));
        assert!(!live.contains(PIXEL_LOOKUP));
        let (base_head, base_tail) = SHADER_SRC.split_once(PIXEL_LOOKUP).expect("lookup present");
        let decl = live_pixels_decl();
        let expected = format!("{base_head}{LIVE_PIXEL_LOOKUP}{base_tail}{decl}");
        assert_eq!(live, expected);
    }

    #[test]
    fn the_live_megakernel_reaches_the_list_and_the_plain_one_does_not() {
        let reached = |source: &str, entry: &str| -> Vec<u32> {
            let (module, info) = &*validated("transport unit", source);
            let index = module
                .entry_points
                .iter()
                .position(|ep| ep.name == entry)
                .expect("entry point exists");
            let uses = info.get_entry_point(index);
            module
                .global_variables
                .iter()
                .filter(|(handle, _)| !uses[*handle].is_empty())
                .filter_map(|(_, var)| var.binding.as_ref().map(|b| b.binding))
                .collect()
        };
        let plain = reached(SHADER_SRC, "transport_main");
        let live = reached(
            megakernel_live_source().expect("live source"),
            "transport_main",
        );
        assert!(!plain.contains(&LIVE_PIXELS_BINDING));
        assert!(live.contains(&LIVE_PIXELS_BINDING));
        let mut without = live;
        without.retain(|binding| *binding != LIVE_PIXELS_BINDING);
        let mut plain_sorted = plain;
        plain_sorted.sort_unstable();
        without.sort_unstable();
        assert_eq!(without, plain_sorted, "only the list binding is added");
    }

    #[test]
    fn the_live_event_wavefront_generate_reaches_the_list() {
        let source = event_wavefront_live_generate_source().expect("live source");
        let (module, info) = &*validated("ew_generate live", source);
        let index = module
            .entry_points
            .iter()
            .position(|ep| ep.name == EwKernel::Generate.entry_point())
            .expect("entry point exists");
        let uses = info.get_entry_point(index);
        let reaches_list = module.global_variables.iter().any(|(handle, var)| {
            !uses[handle].is_empty()
                && var.binding.as_ref().map(|b| b.binding) == Some(LIVE_PIXELS_BINDING)
        });
        assert!(reaches_list);
    }

    #[test]
    fn the_live_reduce_kernel_validates_and_has_its_entry_point() {
        let (module, _) = &*validated("reduce_xyz_live.wgsl", LIVE_REDUCE_SHADER_SRC);
        assert!(
            module
                .entry_points
                .iter()
                .any(|ep| ep.name == LIVE_REDUCE_ENTRY)
        );
    }

    /// The uniform the host writes and the struct the live reduce reads have the same fields, in
    /// the same order, at the same offsets, and the same size.
    #[test]
    fn the_live_reduce_params_match_their_wgsl_struct() {
        use std::mem::offset_of;
        let (module, _) = &*validated("reduce_xyz_live.wgsl", LIVE_REDUCE_SHADER_SRC);
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match &ty.inner {
                naga::TypeInner::Struct { members, span }
                    if ty.name.as_deref() == Some("GpuReduceLiveParams") =>
                {
                    Some((members, *span))
                }
                _ => None,
            })
            .expect("the kernel declares GpuReduceLiveParams");
        let wgsl: Vec<(&str, usize)> = members
            .iter()
            .map(|m| (m.name.as_deref().unwrap_or_default(), m.offset as usize))
            .collect();
        let host = [
            ("num_pixels", offset_of!(GpuReduceLiveParams, num_pixels)),
            ("num_samples", offset_of!(GpuReduceLiveParams, num_samples)),
            (
                "sample_offset",
                offset_of!(GpuReduceLiveParams, sample_offset),
            ),
            ("lost_tail", offset_of!(GpuReduceLiveParams, lost_tail)),
        ];
        assert_eq!(wgsl, host);
        assert_eq!(span as usize, size_of::<GpuReduceLiveParams>());
    }
}
