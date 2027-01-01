//! The two slot totals broken in ways that keep the old words in place: each valid variant is
//! refused with the diagnostic of its own defect and returns another number for a stone whose
//! length is all in the last slot.

use naga::{Expression, Literal};

use super::{edit::Unit, eval, megakernel, with_clamp, zoned_absorb};
use crate::shader_fixtures::shader_test_source;

/// A function with the same words as both totals and the clamp, declared next to them.
const DECOY: &str = "fn zone_decoy_total() -> f32 {
    var total: f32 = ZONE_LEN[0];
    for (var i: u32 = 1u; i < ZONE_SLOTS; i = i + 1u) { total = total + ZONE_LEN[i]; }
    let count = min(material.zones.header.zone_count, ZONE_MAX);
    return total + f32(count);
}
";

/// The two functions that sum the slots.
#[derive(Clone, Copy, Debug)]
enum Kernel {
    Total,
    Rate,
}

impl Kernel {
    const fn function(self) -> &'static str {
        match self {
            Self::Total => "zone_len_total",
            Self::Rate => "zoned_weighted_rate",
        }
    }

    const fn index(self) -> &'static str {
        match self {
            Self::Total => "i",
            Self::Rate => "j",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Total => shader_test_source!("ew_zoned_absorb.generated.wgsl"),
            Self::Rate => shader_test_source!("spectral_transport.generated.wgsl"),
        }
    }

    fn rules(self, source: &str) -> Result<(), String> {
        match self {
            Self::Total => zoned_absorb(source),
            Self::Rate => megakernel(source),
        }
    }

    /// The result when only the last slot holds anything, for the channel 1.
    fn last_slot_result(self, source: &str) -> f32 {
        let unit = Unit::new(source);
        eval::total(
            unit.module(),
            unit.function(self.function()),
            1,
            &|path, index| match (path, index) {
                ("ZONE_LEN", 4) => 7.0,
                ("mass.shapes", 3) => 3.0,
                ("ZONE_SCATTER_ALPHA", 33) => 2.0,
                ("ZONE_SCATTER_SIGMA_S", 1) => 0.5,
                _ => 0.0,
            },
        )
    }

    const fn expected(self) -> f32 {
        match self {
            Self::Total => 7.0,
            Self::Rate => 7.5,
        }
    }

    /// The read of the slot inside the loop.
    fn slot_read(self, unit: &Unit<'_>) -> std::ops::Range<usize> {
        unit.expression(self.function(), |module, function, handle| {
            let Expression::Access { base, .. } = function.expressions[handle] else {
                return false;
            };
            let wanted = match self {
                Self::Total => "ZONE_LEN",
                Self::Rate => "mass.shapes",
            };
            super::super::zone_ir::path_of(module, function, base)
                .is_some_and(|(_, path)| path == wanted)
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum Mutant {
    Stride,
    Offset,
    DeadGuard,
    OtherTotal,
}

impl Mutant {
    const ALL: [Self; 4] = [Self::Stride, Self::Offset, Self::DeadGuard, Self::OtherTotal];

    const fn diagnostic(self) -> &'static str {
        match self {
            Self::Stride | Self::DeadGuard => "induction",
            Self::Offset | Self::OtherTotal => "accumulator",
        }
    }

    fn apply(self, source: &str, kernel: Kernel) -> String {
        let unit = Unit::new(source);
        let name = kernel.function();
        let i = kernel.index();
        let at = unit.body_start(name);
        match self {
            Self::Stride => {
                // The `1u` of `i + 1u`: the start value of the index is no right operand.
                let one = unit.expression(name, |_, function, handle| {
                    matches!(
                        function.expressions[handle],
                        Expression::Literal(Literal::U32(1))
                    ) && function.expressions.iter().any(|(_, user)| {
                        matches!(*user, Expression::Binary {
                            op: naga::BinaryOperator::Add, right, ..
                        } if right == handle)
                    })
                });
                unit.replaced(&[(one, "2u")])
            }
            Self::Offset => {
                let read = match kernel {
                    Kernel::Total => format!("ZONE_LEN[{i} - 1u]"),
                    Kernel::Rate => format!("mass.shapes[{i}]"),
                };
                unit.replaced(&[(kernel.slot_read(&unit), &read)])
            }
            Self::DeadGuard => {
                let real = format!("{i} < ZONE_MAX");
                unit.replaced(&[
                    (
                        at..at,
                        " var dead_slot: u32 = 1u; let dead_guard = dead_slot < ZONE_SLOTS;",
                    ),
                    (unit.slot_condition(name), &real),
                ])
            }
            Self::OtherTotal => unit.replaced(&[
                (at..at, " var other_total: f32 = 0.0;"),
                (unit.return_statement(name), "return other_total;"),
            ]),
        }
    }
}

/// Fails when a rule accepts a loop that misses a slot, or refuses it for another part of the
/// loop.
fn assert_every_mutant_is_refused(source: &str, kernel: Kernel) {
    for mutant in Mutant::ALL {
        let broken = mutant.apply(source, kernel);
        let refused = kernel
            .rules(&broken)
            .expect_err("a broken loop is refused");
        let expected = format!("`{}` {}:", kernel.function(), mutant.diagnostic());
        assert!(
            refused.starts_with(&expected),
            "{kernel:?} {mutant:?}: {refused}"
        );
        assert_ne!(
            kernel.last_slot_result(&broken).to_bits(),
            kernel.expected().to_bits(),
            "{kernel:?} {mutant:?} is a real defect"
        );
    }
}

#[test]
fn each_slot_total_takes_the_last_slot_and_passes_the_rules() {
    for kernel in [Kernel::Total, Kernel::Rate] {
        assert_eq!(kernel.rules(kernel.source()), Ok(()));
        assert_eq!(
            kernel.last_slot_result(kernel.source()).to_bits(),
            kernel.expected().to_bits(),
            "{kernel:?}"
        );
    }
}

#[test]
fn a_broken_slot_loop_is_refused_for_its_own_defect() {
    for kernel in [Kernel::Total, Kernel::Rate] {
        assert_every_mutant_is_refused(kernel.source(), kernel);
    }
}

/// Fails when a rule reads the spelling: a local alias of the bound and a swapped comparison.
#[test]
fn an_equivalent_slot_loop_passes() {
    for kernel in [Kernel::Total, Kernel::Rate] {
        let unit = Unit::new(kernel.source());
        let name = kernel.function();
        let i = kernel.index();
        let at = unit.body_start(name);
        let aliased = format!("{i} < last_slot");
        let swapped = format!("ZONE_SLOTS > {i}");
        for source in [
            unit.replaced(&[
                (at..at, " let last_slot = ZONE_SLOTS;"),
                (unit.slot_condition(name), &aliased),
            ]),
            unit.replaced(&[(unit.slot_condition(name), &swapped)]),
        ] {
            assert_eq!(kernel.rules(&source), Ok(()), "{kernel:?}");
        }
    }
}

/// Fails when a mutation or a rule depends on the layout of the text, or takes the decoy for the
/// function it guards.
#[test]
fn the_same_mutations_are_refused_after_reformatting() {
    for kernel in [Kernel::Total, Kernel::Rate] {
        let unit = Unit::new(kernel.source());
        let name = kernel.function();
        let i = kernel.index();
        let start = unit.function_start(name);
        let condition = format!("{i}\n        /* {i} < ZONE_SLOTS */ <\n        ZONE_SLOTS");
        let read = match kernel {
            Kernel::Total => format!("ZONE_LEN[\n            {i} // {i}\n        ]"),
            Kernel::Rate => format!("mass.shapes[\n            {i} /* slot */ - 1u\n        ]"),
        };
        let reformatted = unit.replaced(&[
            (start..start, DECOY),
            (unit.slot_condition(name), &condition),
            (kernel.slot_read(&unit), &read),
        ]);
        assert_eq!(kernel.rules(&reformatted), Ok(()), "{kernel:?}");
        assert_every_mutant_is_refused(&reformatted, kernel);
    }
}

/// Fails when the clamp rule or its mutation follows the layout of the clamp.
#[test]
fn the_clamp_rule_holds_for_every_layout_of_the_clamp() {
    let source = shader_test_source!("ew_zoned_absorb.generated.wgsl");
    for layout in [
        "min(\n        material.zones.header.zone_count,\n        ZONE_MAX,\n    )",
        "min( /* at most */ material . zones . header . zone_count , // the CPU's\n        ZONE_MAX )",
    ] {
        let spelled = with_clamp(source, layout);
        assert_eq!(zoned_absorb(&spelled), Ok(()));
        let unclamped = with_clamp(&spelled, "material.zones.header.zone_count");
        let refused = zoned_absorb(&unclamped).expect_err("the clamp is gone");
        assert!(
            refused.contains("`material.zones.header.zone_count` unclamped"),
            "{refused}"
        );
    }
}
