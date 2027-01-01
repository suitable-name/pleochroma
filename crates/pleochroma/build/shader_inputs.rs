//! Ordered pieces and standalone inputs of generated WGSL.

// One inventory for dependency discovery and embedded host-test inputs.
macro_rules! shader_inputs {
    ($( $group:ident { $( $path:literal ),+ $(,)? } )+) => {
        $(pub const $group: &[&str] = &[$($path),+];)+

        #[must_use]
        pub fn paths() -> impl Iterator<Item = &'static str> {
            [$($group),+].into_iter().flatten().copied()
        }

        /// The text of a shader input, compiled into this crate.
        ///
        /// # Panics
        ///
        /// When `path` is not one of the inputs.
        #[cfg(feature = "embedded-shaders")]
        #[must_use]
        pub fn embedded(path: &str) -> &'static str {
            match path {
                $($($path => include_str!(concat!("../src/renderer/shaders/", $path)),)+)+
                _ => panic!("unknown shader input {path}"),
            }
        }
    };
}

shader_inputs! {
    TRANSPORT_PHYSICS_PIECES {
        "transport_physics/01_prelude_polarization.wgsl",
        "transport_physics/02_biaxial_eigenmodes.wgsl",
        "transport_physics/03_dispersion_absorption_frosted.wgsl",
        "transport_physics/04_scattering.wgsl",
        "transport_physics/05_nee_env_sampling.wgsl",
        "transport_physics/06_uniaxial_fullwave_complex.wgsl",
        "transport_physics/07_uniaxial_fullwave_solve.wgsl",
        "transport_physics/07b_crystal_roots.wgsl",
        "transport_physics/07c_crystal_fields.wgsl",
        "transport_physics/07d_crystal_linear.wgsl",
        "transport_physics/07e_crystal_boundary.wgsl",
        "transport_physics/08_exit_splitting.wgsl",
        "transport_physics/09_lighting_presets.wgsl",
        "transport_physics/10_concave_tools.wgsl",
        "transport_physics/10b_concave_carve.wgsl",
        "transport_physics/11_oriented_scattering.wgsl",
        "transport_physics/12_bragg_domains.wgsl",
        "transport_physics/13_surface_ggx.wgsl",
    }
    TRANSPORT_BOUNCE_PIECES {
        "transport_bounce/01_header_and_constants.wgsl",
        "transport_bounce/02_scene_bindings.wgsl",
        "transport_bounce/03_rng_and_spectral_tables.wgsl",
        "transport_bounce/04_studio_and_hdr_environment.wgsl",
        "transport_bounce/05_intersect_and_edge_rounding.wgsl",
        "transport_bounce/06_nee_sampling.wgsl",
        "transport_bounce/07_camera_and_mode_selection.wgsl",
        "transport_bounce/07b_bounce_phases_types.wgsl",
        "transport_bounce/08a_index_setup.wgsl",
        "transport_bounce/08b_extend_scatter.wgsl",
        "transport_bounce/08b2_extend_scatter_commit.wgsl",
        "transport_bounce/08c_surface.wgsl",
        "transport_bounce/08d_arms_frosted_tir_uni_entry.wgsl",
        "transport_bounce/08e_arms_uni_internal_generic.wgsl",
        "transport_bounce/08e1_generic_arm_core.wgsl",
        "transport_bounce/08e2_crystal_bounce.wgsl",
        "transport_bounce/08f_dispatch_split_tail_step.wgsl",
        "transport_bounce/09_finalize_and_ray_gen.wgsl",
    }
    TRANSPORT_FUNCTIONS_PIECES {
        "transport_functions/01_polarization_fresnel_tir.wgsl",
        "transport_functions/02_dispersion_absorption_uniaxial_index.wgsl",
        "transport_functions/03_frosted_and_scattering.wgsl",
        "transport_functions/04_biaxial_and_scatter_extinguish.wgsl",
        "transport_functions/05_uniaxial_fullwave_and_exit_splitting.wgsl",
        "transport_functions/06_assigned_mode_and_balance.wgsl",
        "transport_functions/09_oriented_scattering.wgsl",
        "transport_functions/10_bragg.wgsl",
        "transport_functions/11_surface.wgsl",
    }
    ZONING_PIECES {
        "zoning/01_zone_table.wgsl",
        "zoning/02_zone_kernel.wgsl",
        "zoning/03_zone_absorption.wgsl",
    }
    EW_KERNELS {
        "event_wavefront/ew_generate.wgsl",
        "event_wavefront/ew_extend.wgsl",
        "event_wavefront/ew_scatter.wgsl",
        "event_wavefront/ew_scatter_oriented.wgsl",
        "event_wavefront/ew_nee_hg.wgsl",
        "event_wavefront/ew_surface.wgsl",
        "event_wavefront/ew_zoned_absorb.wgsl",
        "event_wavefront/ew_arm_frosted.wgsl",
        "event_wavefront/ew_arm_tir.wgsl",
        "event_wavefront/ew_arm_uni_entry.wgsl",
        "event_wavefront/ew_arm_uni_entry_transmit.wgsl",
        "event_wavefront/ew_arm_uni_entry_finish.wgsl",
        "event_wavefront/ew_arm_uni_internal.wgsl",
        "event_wavefront/ew_arm_uni_internal_transmit.wgsl",
        "event_wavefront/ew_arm_generic.wgsl",
        "event_wavefront/ew_split_resolve.wgsl",
        "event_wavefront/ew_tail.wgsl",
        "event_wavefront/ew_finalize.wgsl",
    }
    WHITTED_PIECES {
        "whitted/00_bindings.wgsl",
        "whitted/10_exp.wgsl",
        "whitted/20_studio.wgsl",
        "whitted/30_environment.wgsl",
        "whitted/40_intersect.wgsl",
        "whitted/50_chain.wgsl",
        "whitted/60_frame.wgsl",
    }
    INDIVIDUAL {
        "spectral_transport.wgsl",
        "wavefront_transport.wgsl",
        "spectral_transport_staged.wgsl",
        "event_wavefront/00_common.wgsl",
        "sorted_queues.wgsl",
        "sorted_wavefront.wgsl",
        "sorted_prepare.wgsl",
        "environment.wgsl",
        "environment_sun.wgsl",
        "environment_b.wgsl",
        "furnace.wgsl",
        "reduce_xyz.wgsl",
        "layout_echo.wgsl",
        "phase1_layout_echo.wgsl",
        "phase2_layout_echo.wgsl",
        "zoning/zone_table_echo.wgsl",
        "zoning/zone_kernel_echo.wgsl",
    }
}
