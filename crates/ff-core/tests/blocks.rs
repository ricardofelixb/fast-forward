//! The public block catalog.
use std::collections::BTreeSet;

use ff_core::{BlockKind, BlockParamType, block_catalog};

#[test]
fn defaults_and_names_are_valid() {
    let kinds = block_catalog()
        .iter()
        .map(|spec| spec.kind)
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            BlockKind::Osc,
            BlockKind::Noise,
            BlockKind::Filter,
            BlockKind::Env,
            BlockKind::Lfo,
            BlockKind::Amp,
            BlockKind::Drive,
            BlockKind::Delay,
            BlockKind::Reverb,
        ]
    );
    assert_eq!(
        block_catalog()
            .iter()
            .filter(|spec| spec.scope == "track")
            .count(),
        3
    );
    for spec in block_catalog() {
        let mut names = BTreeSet::new();
        for param in spec.params {
            assert!(names.insert(param.name));
            match param.ty {
                BlockParamType::Float { default, min, max } => {
                    assert!((min..=max).contains(&default));
                }
                BlockParamType::Integer { default, min, max } => {
                    assert!((min..=max).contains(&default));
                }
                BlockParamType::Choice { default, values } => assert!(values.contains(&default)),
                BlockParamType::Modulation => assert!(param.modulation.is_some()),
            }
        }
        assert_eq!(
            spec.inputs.iter().collect::<BTreeSet<_>>().len(),
            spec.inputs.len()
        );
        assert_eq!(spec.outputs, ["out"]);
    }
}
