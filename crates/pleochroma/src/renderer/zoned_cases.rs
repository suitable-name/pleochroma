//! The zoned stones the GPU checks render.
//!
//! One fixture list shared by the Tier 3 statistical image comparisons
//! (`estimator_check::run_image_comparison_zoned`), the GPU harness and the `gpu_backend`
//! tests, so each of them exercises the same shapes.
//!
//! Every stone (except [`zoned_opal_material`]) is a colorless diamond whose absorption is
//! replaced by zones. Each is sized to [`ZONED_PATH_SCALE`] millimetres per model unit, so a
//! round brilliant of model girdle radius about 1 is about 6 mm wide. Zone geometry is in stone
//! millimetres, with the origin at the model origin and the stone's axis along +Y.

use glam::{DVec3, Vec3};

use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    inclusions::bragg::StructureSpec,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
    zoning::{
        MAX_SOFTNESS_MM, MIN_SOFTNESS_MM, Zone, ZoneAbsorption, ZoneFrame, ZoneShape,
        ZonedAbsorption,
    },
};

/// Millimetres per model unit of every fixture below.
pub const ZONED_PATH_SCALE: f32 = 3.0;

/// One zoned test stone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZonedImageCase {
    /// Halves split by the plane `x = 0`: red-absorbing on one side, blue on the other.
    Bicolor,
    /// Watermelon: a trigonal prism tube (axis +Y) inside a base zone, capped by a half space.
    /// Exercises the prism and a second override.
    Watermelon,
    /// Two sectors about +Y, one narrow and one wider than pi. Exercises both sector forms.
    Sectors,
    /// A slab and a cylinder tube. Exercises the slab and the cylinder.
    SlabAndTube,
    /// [`Self::Bicolor`] with a 1.2 mm smoothstep boundary. Exercises the soft kernel.
    SoftBicolor,
    /// The prism-tube stone with a 0.8 mm smoothstep boundary. Exercises the soft kernel on a
    /// curved/kinked depth.
    SoftWatermelon,
    /// A prism tube whose zone tensor is dichroic (`AbsorptionTensor::uniaxial`, green Along,
    /// blue-green Across) on a trigonal host with birefringence 0.02. The only case with a
    /// pleochroic zone: it exercises the per-ray eigenmode evaluation of the zone alphas, which
    /// every other case (isotropic tensors) never reaches.
    DichroicRim,
}

impl ZonedImageCase {
    /// Every case, in report order.
    pub const ALL: [Self; 7] = [
        Self::Bicolor,
        Self::Watermelon,
        Self::Sectors,
        Self::SlabAndTube,
        Self::SoftBicolor,
        Self::SoftWatermelon,
        Self::DichroicRim,
    ];

    /// A short label for reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bicolor => "zoned bicolor (half space)",
            Self::Watermelon => "zoned watermelon (prism tube + cap)",
            Self::Sectors => "zoned sectors (narrow + wide)",
            Self::SlabAndTube => "zoned slab + cylinder tube",
            Self::SoftBicolor => "zoned bicolor, soft 1.2 mm boundary",
            Self::SoftWatermelon => "zoned watermelon, soft 0.8 mm boundary",
            Self::DichroicRim => "zoned dichroic rim (uniaxial tensor, trigonal host)",
        }
    }

    /// The zoning of this case.
    #[must_use]
    pub fn zoning(self) -> ZonedAbsorption {
        match self {
            Self::Bicolor => bicolor(0.0),
            Self::SoftBicolor => bicolor(1.2),
            Self::Watermelon => watermelon(0.0),
            Self::SoftWatermelon => watermelon(0.8),
            Self::Sectors => sectors(),
            Self::SlabAndTube => slab_and_tube(),
            Self::DichroicRim => dichroic_rim(),
        }
    }

    /// The stone: a colorless diamond (a birefringent trigonal host for
    /// [`Self::DichroicRim`]) with this case's zones and [`ZONED_PATH_SCALE`].
    #[must_use]
    pub fn material(self) -> GemMaterial {
        let host = if self == Self::DichroicRim {
            trigonal_host()
        } else {
            GemMaterial::diamond()
        };
        host.with_zoning(self.zoning())
            .with_absorption_path_scale(ZONED_PATH_SCALE)
    }
}

/// The diamond with a uniaxial trigonal optical description: crystal system Trigonal,
/// birefringence 0.02, and the c axis along +Y (the stone axis). The host therefore counts as
/// anisotropic because it is noncubic and has a nonzero principal-index offset.
fn trigonal_host() -> GemMaterial {
    let mut host = GemMaterial::diamond();
    host.crystal_system = CrystalSystem::Trigonal;
    host.optical_character = OpticalCharacter::UniaxialPositive;
    host.birefringence_delta = 0.02;
    host.c_axis = Vec3::Y;
    host
}

fn band(center_nm: f32, width_nm: f32, peak_per_mm: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        center_nm,
        width_nm,
        peak_per_mm,
    )]))
}

fn clear() -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()))
}

fn red_absorbing() -> ZoneAbsorption {
    band(620.0, 50.0, 0.25)
}

fn blue_absorbing() -> ZoneAbsorption {
    band(450.0, 40.0, 0.30)
}

fn green_absorbing() -> ZoneAbsorption {
    band(540.0, 45.0, 0.30)
}

const fn zoned(base: ZoneAbsorption, zones: Vec<Zone>, softness_mm: f32) -> ZonedAbsorption {
    ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base,
        zones,
        boundary_softness_mm: softness_mm,
        follows_axis: false,
    }
}

fn bicolor(softness_mm: f32) -> ZonedAbsorption {
    zoned(
        red_absorbing(),
        vec![Zone {
            shape: ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: 0.0,
            },
            absorption: blue_absorbing(),
        }],
        softness_mm,
    )
}

/// The bicolor fixture written the other way round.
///
/// The BLUE band is the base and the RED band is the override on the `-X` half space. This is
/// the same stone as [`ZonedImageCase::Bicolor`] (red for `x < 0`, blue for `x > 0`), so a
/// renderer that handles zone crossings consistently renders both identically.
#[must_use]
pub fn mirrored_bicolor_material() -> GemMaterial {
    GemMaterial::diamond()
        .with_zoning(zoned(
            blue_absorbing(),
            vec![Zone {
                shape: ZoneShape::HalfSpace {
                    normal: -DVec3::X,
                    offset: 0.0,
                },
                absorption: red_absorbing(),
            }],
            0.0,
        ))
        .with_absorption_path_scale(ZONED_PATH_SCALE)
}

/// Precious Opal (White) with the bicolor zones and its default play-of-color structure.
///
/// A zoned host that also holds a Bragg domain structure, rendered by
/// `bounce_scatter_sample_zoned_bragg`. Deliberately not in [`ZonedImageCase::ALL`]: that
/// list drives the per-segment echo baselines and the mean-relative-tolerance loop, and a
/// Bragg stone's noise is another question.
///
/// # Panics
///
/// Panics if `"Precious Opal (White)"` is ever removed or loses its default structure.
#[must_use]
pub fn zoned_opal_material() -> GemMaterial {
    let name = "Precious Opal (White)";
    GemMaterial::by_name(name)
        .expect("\"Precious Opal (White)\" is a built-in material")
        .with_zoning(bicolor(0.0))
        .with_absorption_path_scale(ZONED_PATH_SCALE)
        .with_structure_spec(
            &StructureSpec::default_for(name).expect("the opal has a default structure"),
        )
}

fn watermelon(softness_mm: f32) -> ZonedAbsorption {
    zoned(
        green_absorbing(),
        vec![
            Zone {
                shape: ZoneShape::CoaxialPrism {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    n_sides: 3,
                    r_in: 0.0,
                    r_out: 1.8,
                    phase: 0.4,
                },
                absorption: red_absorbing(),
            },
            Zone {
                shape: ZoneShape::HalfSpace {
                    normal: DVec3::Y,
                    offset: 0.8,
                },
                absorption: blue_absorbing(),
            },
        ],
        softness_mm,
    )
}

/// A clear stone with a dichroic trigonal-prism rim (axis +Y, apothems 1.0 to 1.8 mm): the
/// Along (ordinary) band absorbs green, the Across (extraordinary) band blue-green.
///
/// The zone's tensor is the one a two-color pattern zone makes
/// (`AbsorptionTensor::uniaxial(along, across)`); the table carries both band sets.
fn dichroic_rim() -> ZonedAbsorption {
    zoned(
        clear(),
        vec![Zone {
            shape: ZoneShape::CoaxialPrism {
                axis_point: DVec3::ZERO,
                axis_dir: DVec3::Y,
                n_sides: 3,
                r_in: 1.0,
                r_out: 1.8,
                phase: 0.4,
            },
            absorption: ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(540.0, 45.0, 0.30)],
                vec![AbsorptionBand::new(490.0, 50.0, 0.30)],
            )),
        }],
        0.0,
    )
}

fn sectors() -> ZonedAbsorption {
    zoned(
        clear(),
        vec![
            Zone {
                shape: ZoneShape::Sector {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    angle_from: 0.3,
                    angle_to: 1.9,
                },
                absorption: red_absorbing(),
            },
            Zone {
                shape: ZoneShape::Sector {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    angle_from: 2.4,
                    angle_to: 5.9,
                },
                absorption: blue_absorbing(),
            },
        ],
        0.0,
    )
}

fn slab_and_tube() -> ZonedAbsorption {
    zoned(
        clear(),
        vec![
            Zone {
                shape: ZoneShape::Slab {
                    normal: DVec3::Z,
                    offset_min: -1.2,
                    offset_max: 1.2,
                },
                absorption: green_absorbing(),
            },
            Zone {
                shape: ZoneShape::CoaxialCylinder {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    r_in: 0.6,
                    r_out: 1.6,
                },
                absorption: red_absorbing(),
            },
        ],
        0.0,
    )
}

/// One zoning that reaches branches of the zone kernel that [`ZonedImageCase::ALL`] leaves out.
#[derive(Debug, Clone)]
pub struct KernelBranchFixture {
    /// A short label for reports.
    pub label: &'static str,
    /// The zoning.
    pub zoning: ZonedAbsorption,
}

/// Zonings for the per-segment kernel twin test only.
///
/// They are the soft slab, soft cylinder and soft sector, a full-turn sector (also at both
/// softness limits, as is the slab), a prism with more
/// than three sides, and solid (`r_in = 0`) prism and cylinder. They are not image cases, so
/// [`ZonedImageCase::ALL`] (which drives the image comparisons) stays as it is.
#[must_use]
pub fn kernel_branch_fixtures() -> Vec<KernelBranchFixture> {
    let slab = |softness_mm: f32| {
        zoned(
            clear(),
            vec![Zone {
                shape: ZoneShape::Slab {
                    normal: DVec3::Z,
                    offset_min: -1.2,
                    offset_max: 1.2,
                },
                absorption: green_absorbing(),
            }],
            softness_mm,
        )
    };
    let tube = |r_in: f64, r_out: f64, softness_mm: f32| {
        zoned(
            clear(),
            vec![Zone {
                shape: ZoneShape::CoaxialCylinder {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    r_in,
                    r_out,
                },
                absorption: red_absorbing(),
            }],
            softness_mm,
        )
    };
    let sector = |angle_from: f64, angle_to: f64, softness_mm: f32| {
        zoned(
            clear(),
            vec![Zone {
                shape: ZoneShape::Sector {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    angle_from,
                    angle_to,
                },
                absorption: blue_absorbing(),
            }],
            softness_mm,
        )
    };
    let prism = |n_sides: u32, r_in: f64, r_out: f64, softness_mm: f32| {
        zoned(
            clear(),
            vec![Zone {
                shape: ZoneShape::CoaxialPrism {
                    axis_point: DVec3::ZERO,
                    axis_dir: DVec3::Y,
                    n_sides,
                    r_in,
                    r_out,
                    phase: 0.2,
                },
                absorption: green_absorbing(),
            }],
            softness_mm,
        )
    };
    let fixture = |label, zoning| KernelBranchFixture { label, zoning };
    vec![
        fixture("soft slab", slab(1.0)),
        fixture("soft cylinder tube", tube(0.6, 1.6, 0.9)),
        fixture("soft sector", sector(0.3, 1.9, 0.7)),
        fixture("wide sector", sector(0.3, 4.4, 0.0)),
        fixture("full-turn sector", sector(0.0, std::f64::consts::TAU, 0.0)),
        // The softness limits `validate` accepts, on the kernel's clamp branch: a full-turn
        // sector (an unbounded side distance) and a slab at each end of the range.
        fixture(
            "full-turn sector at the minimum softness",
            sector(0.0, std::f64::consts::TAU, MIN_SOFTNESS_MM),
        ),
        fixture(
            "full-turn sector at the maximum softness",
            sector(0.0, std::f64::consts::TAU, MAX_SOFTNESS_MM),
        ),
        fixture("slab at the minimum softness", slab(MIN_SOFTNESS_MM)),
        fixture("slab at the maximum softness", slab(MAX_SOFTNESS_MM)),
        fixture("five-sided prism tube", prism(5, 0.6, 1.7, 0.0)),
        fixture("soft six-sided prism tube", prism(6, 0.6, 1.7, 0.8)),
        fixture("solid prism", prism(6, 0.0, 1.5, 0.0)),
        fixture("solid cylinder", tube(0.0, 1.3, 0.0)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kernel_branch_fixture_is_valid_and_gpu_renderable() {
        for fixture in kernel_branch_fixtures() {
            let material = GemMaterial::diamond()
                .with_zoning(fixture.zoning.clone())
                .with_absorption_path_scale(ZONED_PATH_SCALE);
            let zoning = material.zoning.as_ref().expect("zoned");
            assert_eq!(zoning.validate(), Ok(()), "{}", fixture.label);
            assert!(material.gpu_supported(), "{}", fixture.label);
        }
    }

    #[test]
    fn every_fixture_is_valid_and_gpu_renderable() {
        for case in ZonedImageCase::ALL {
            let material = case.material();
            let zoning = material.zoning.as_ref().expect("zoned");
            assert_eq!(zoning.validate(), Ok(()), "{}", case.label());
            assert!(material.gpu_supported(), "{}", case.label());
        }
    }

    #[test]
    fn the_mirrored_bicolor_is_valid_and_gpu_renderable() {
        let material = mirrored_bicolor_material();
        let zoning = material.zoning.as_ref().expect("zoned");
        assert_eq!(zoning.validate(), Ok(()));
        assert!(material.gpu_supported());
    }

    #[test]
    fn the_zoned_opal_is_valid_gpu_renderable_and_structured() {
        let material = zoned_opal_material();
        let zoning = material.zoning.as_ref().expect("zoned");
        assert_eq!(zoning.validate(), Ok(()));
        assert!(material.gpu_supported());
        assert!(
            material
                .oriented_inclusions()
                .expect("the opal has an inclusion set")
                .structure()
                .is_some()
        );
    }
}
