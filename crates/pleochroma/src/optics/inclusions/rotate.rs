//! Turning a resolved family set with the stone.
//!
//! A Stone Pose rotates the whole stone about the model origin. The silk, needles and platelets
//! are fixed in the stone, so every direction the set holds turns with the same rotation.

use super::{CrystalFrame, InclusionSet};
use glam::Mat3;

impl InclusionSet {
    /// The set turned by the rotation `r`: every family direction, the remembered crystal frame
    /// and the Bragg structure (its lamella normal and its lattice, see
    /// `BraggStructure::rotated`) are the stone's own and turn with it. A family without a
    /// direction (random needles) has nothing to turn.
    #[must_use]
    pub fn rotated(&self, r: Mat3) -> Self {
        let mut out = *self;
        for family in &mut out.families[..usize::from(self.len)] {
            family.dir = r * family.dir;
        }
        out.structure = self.structure.map(|s| s.rotated(r));
        out.frame = self.frame.map(|f| CrystalFrame {
            c: r * f.c,
            a1: r * f.a1,
            a2: r * f.a2,
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{CrystalDir, Family, FamilyKind},
        *,
    };
    use glam::Vec3;

    fn families() -> [Family; 2] {
        [
            Family {
                kind: FamilyKind::Needle,
                dir: CrystalDir::AlongC,
                sigma: 0.2,
                p: 2,
                lobe: 0.05,
                rho: 0.0,
            },
            Family {
                kind: FamilyKind::RandomNeedle,
                dir: CrystalDir::AlongC,
                sigma: 0.1,
                p: 2,
                lobe: 0.05,
                rho: 0.0,
            },
        ]
    }

    /// Family directions and the remembered frame turn with the rotation; a random-needle family
    /// keeps its zero direction.
    #[test]
    fn family_directions_and_the_frame_turn_with_the_rotation() {
        let frame = CrystalFrame::new(Vec3::Y, Some(Vec3::X));
        let set = frame.resolve(&families());
        let r = Mat3::from_rotation_y(0.7) * Mat3::from_rotation_x(1.1);
        let turned = set.rotated(r);
        assert!((turned.families()[0].dir - r * Vec3::Y).length() < 1e-6);
        assert_eq!(turned.families()[1].dir, Vec3::ZERO);
        let f = turned.frame.expect("the frame is kept");
        assert!((f.c - r * Vec3::Y).length() < 1e-6);
        assert!((f.a1 - r * Vec3::X).length() < 1e-6);
        assert!((f.a2 - r * frame.a2).length() < 1e-6);
    }

    /// A set with a family and a Bragg structure: the family direction, the lamella normal and
    /// the lattice map all turn with a 30 degree turn about X.
    #[test]
    fn the_bragg_structure_turns_with_the_set() {
        use super::super::bragg::{BraggParams, BraggStructure};
        let normal = Vec3::new(0.0, 0.6, 0.8);
        let structure = BraggStructure::new(BraggParams {
            seed: 7,
            cell_size: 0.2,
            lambda_range_nm: (440.0, 680.0),
            purity: 0.05,
            coverage: 0.8,
            peak_reflectance: 0.6,
            mosaic: 0.03,
            normal,
        });
        let set = CrystalFrame::new(Vec3::Y, None)
            .resolve(&families()[..1])
            .with_structure(structure);
        let r = Mat3::from_rotation_x(30.0_f32.to_radians());
        let turned = set.rotated(r);
        assert!((turned.families()[0].dir - r * Vec3::Y).length() < 1e-6);
        let before = set.structure().expect("the structure is kept");
        let after = turned.structure().expect("the structure is kept");
        assert!((after.normal - r * normal).length() < 1e-6);
        let expected = before.lattice_from_world * r.transpose();
        for (got, want) in after
            .lattice_from_world
            .to_cols_array()
            .iter()
            .zip(expected.to_cols_array())
        {
            assert!((got - want).abs() < 1e-6);
        }
    }

    /// Rotating by the identity changes nothing.
    #[test]
    fn the_identity_rotation_keeps_the_set() {
        let set = CrystalFrame::new(Vec3::Y, None).resolve(&families());
        assert_eq!(set.rotated(Mat3::IDENTITY), set);
    }
}
