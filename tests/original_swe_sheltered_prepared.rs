/// Exact original selected weekly rule, projected only from explicitly
/// supplied synthetic observations. No game recruitment or random growth model.
use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts},
    on_actions::{
        Period, PulseCatalog, PulseRunError, PulseRunIssue, PulseRunner, PulseScope, Schedule,
        Selection,
    },
    runtime::RuntimeWorld,
    scheduler::GameHour,
    scripted_effects::{ExpansionLimits, ScriptedEffectCatalog},
    scripted_triggers::ScriptedTriggerCatalog,
    triggers::Scope,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const EFFECT_SOURCE: &str = "common/scripted_effects/SWE_scripted_effects.txt";
const TRIGGER_SOURCE: &str = "common/scripted_triggers/SWE_scripted_triggers.txt";
const CURRENT: &str = "SWE_train_the_sheltered_manpower_current_manpower";
const CAP: &str = "SWE_train_the_sheltered_manpower_current_cap";
const EFFECTS: [&str; 5] = [
    "SWE_calc_communist_folkhemmet",
    "SWE_is_norway_mostly_occupied",
    "SWE_is_finland_mostly_occupied",
    "SWE_is_denmark_mostly_occupied",
    "SWE_is_ice_mostly_occupied",
];
const ELIGIBLE: &str = "is_eligible_for_train_the_sheltered";

fn country(tag: &str) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some(tag.into());
    f
}
fn world(current: f64, cap: Option<f64>) -> RuntimeWorld {
    let mut w = RuntimeWorld::default();
    let mut swe = country("SWE");
    swe.triggers
        .country
        .dynamic_modifiers
        .insert("SWE_folkhemmet_communism".into(), false);
    swe.triggers.country.flags.extend([
        ("SWE_has_unlocked_vattenfall_upgrade".into(), true),
        ("SWE_has_activated_train_the_sheltered".into(), false),
    ]);
    swe.triggers.country.completed_focuses.extend([
        ("SWE_strike_the_capitalist_beast_down".into(), false),
        ("SWE_train_the_sheltered".into(), true),
    ]);
    swe.triggers.country.wars_with.insert("DEN".into(), false);
    swe.variables.insert(CURRENT.into(), current);
    if let Some(cap) = cap {
        swe.variables.insert(CAP.into(), cap);
    }
    w.countries.insert("SWE".into(), swe);
    for tag in ["NOR", "FIN", "DEN", "ICE"] {
        let mut f = country(tag);
        f.triggers
            .country
            .flags
            .insert("SWE_already_capped_once".into(), true);
        if tag == "DEN" {
            f.triggers.country.capitulated = Some(true);
        }
        w.countries.insert(tag.into(), f);
    }
    w
}

#[test]
#[ignore = "requires installed original HOI4_DIR; explicitly synthetic observations only"]
fn complete_original_swe_cap_correction_with_explicit_prepared_bindings_and_literal_guards() {
    let root = PathBuf::from(std::env::var_os("HOI4_DIR").expect("HOI4_DIR"));
    let path = root.join("common/on_actions/09_aat_on_actions.txt");
    let before = std::fs::read(&path).unwrap();
    let effects_before = std::fs::read(root.join(EFFECT_SOURCE)).unwrap();
    let triggers_before = std::fs::read(root.join(TRIGGER_SOURCE)).unwrap();
    let mut catalog = PulseCatalog::default();
    catalog
        .add_text(
            "common/on_actions/09_aat_on_actions.txt",
            std::str::from_utf8(&before).unwrap(),
        )
        .unwrap();
    let candidates: Vec<_> = catalog
        .declarations()
        .iter()
        .enumerate()
        .filter(|(_, d)| d.hook.period == Period::Weekly && d.hook.tag.as_deref() == Some("SWE"))
        .collect();
    assert_eq!(candidates.len(), 2);
    let selected: Vec<_> = candidates
        .into_iter()
        .filter(|(_, d)| d.effect_members.len() == 2)
        .collect();
    assert_eq!(selected.len(), 1);
    let (id, d) = selected[0];
    assert!(d.verified_shape());
    assert_eq!(d.effect_members, vec![0, 1]);
    let scripted = ScriptedEffectCatalog::load_original(&root).unwrap();
    let triggers = ScriptedTriggerCatalog::load_original(&root).unwrap();
    let effect_bindings =
        BTreeMap::from_iter(EFFECTS.map(|name| (name.to_string(), PathBuf::from(EFFECT_SOURCE))));
    let trigger_bindings = BTreeMap::from([(ELIGIBLE.to_owned(), PathBuf::from(TRIGGER_SOURCE))]);
    for (current, cap, expected) in [
        (120.0, Some(100.0), true),
        (120.0, None, false),
        (80.0, Some(100.0), false),
    ] {
        let w = world(current, cap);
        let mut runner = PulseRunner::new(
            w,
            &catalog,
            vec![Selection {
                declaration: id,
                scope: PulseScope::Country("SWE".into()),
                schedule: Schedule::Once(GameHour(0)),
            }],
        )
        .unwrap()
        .with_literal_scope_blocks();
        runner
            .prepare_scripted_effects_and_triggers(
                &scripted,
                &effect_bindings,
                &triggers,
                &trigger_bindings,
                ExpansionLimits::default(),
            )
            .unwrap();
        let invocations: Vec<_> = (0..2)
            .flat_map(|effect| {
                runner
                    .prepared_scripted_effect(id, effect)
                    .unwrap()
                    .invocations
                    .iter()
            })
            .collect();
        assert_eq!(invocations.len(), EFFECTS.len());
        let names: BTreeSet<_> = invocations
            .iter()
            .map(|call| {
                assert_eq!(call.definition.path, Path::new(EFFECT_SOURCE));
                call.definition.name.as_str()
            })
            .collect();
        assert_eq!(names, BTreeSet::from(EFFECTS));
        let bindings: Vec<_> = (0..2)
            .flat_map(|effect| runner.prepared_scripted_limits(id, effect).unwrap().iter())
            .flat_map(|limit| limit.invocations.iter())
            .collect();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].definition.name, ELIGIBLE);
        assert_eq!(bindings[0].definition.path, Path::new(TRIGGER_SOURCE));
        match runner.advance_budgeted(GameHour(0), 1) {
            Ok(batch) if expected => {
                assert_eq!(batch.receipts.len(), 1);
                assert_eq!(batch.receipts[0].applied, 1);
                assert_eq!(runner.world().countries["SWE"].variables[CURRENT], 100.0);
                assert_eq!(runner.world().countries["SWE"].variables[CAP], 100.0);
            }
            Err(PulseRunError::Halted { failure, receipts }) if !expected => {
                assert!(receipts.is_empty());
                match failure.issue {
                    PulseRunIssue::ScriptedHalt { reason, .. }
                    | PulseRunIssue::ScriptedTriggerHalt { reason, .. } => {
                        if cap.is_none() {
                            assert_eq!(reason, HaltReason::UnknownCondition);
                        } else {
                            assert!(matches!(
                                reason,
                                HaltReason::InvalidShape | HaltReason::UnsupportedEffect
                            ));
                        }
                    }
                    other => panic!("expected preserved source halt: {other:?}"),
                }
                assert_eq!(runner.world().countries["SWE"].variables[CURRENT], current);
            }
            actual => panic!("unexpected original hook projection: {actual:?}"),
        }
        assert_eq!(
            runner.world().countries["SWE"].variables.len(),
            1 + usize::from(cap.is_some())
        );
        assert_eq!(
            runner.world().countries["SWE"].triggers.country.flags.len(),
            2
        );
        assert!(runner.world().global_flags.is_empty());
        for tag in ["NOR", "FIN", "DEN", "ICE"] {
            assert!(
                runner.world().countries[tag].triggers.country.flags["SWE_already_capped_once"]
            );
            assert!(runner.world().countries[tag].variables.is_empty());
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        std::fs::read(root.join(EFFECT_SOURCE)).unwrap(),
        effects_before
    );
    assert_eq!(
        std::fs::read(root.join(TRIGGER_SOURCE)).unwrap(),
        triggers_before
    );
}
