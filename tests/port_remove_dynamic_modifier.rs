use hoi4_data_engine::{
    effects::{
        DynamicModifierRegistryError as RegistryError, HaltReason, RuntimeFacts,
        VerifiedRemovableDynamicModifiers, execute,
    },
    events::Catalog,
    focus_rules::{FocusCompletionError, project_confirmed_world_focus_completion},
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};
fn registry() -> VerifiedRemovableDynamicModifiers {
    VerifiedRemovableDynamicModifiers::from_direct_definitions(&parse("economic={enable={always=yes} icon=GFX_test consumer_goods_factor=local_cost stability_factor=local_stability} other={enable={always=yes} icon=GFX_test industrial_capacity_factory=0.1} ignored={on_remove={unknown=yes}}").unwrap(),&["economic","other"]).unwrap()
}
fn country() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("AST".into());
    f.triggers.country.stability = Some(0.5);
    f.triggers.country.war_support = Some(0.4);
    f.country_political_power = Some(50.0);
    f.verified_removable_dynamic_modifiers = registry();
    f.triggers
        .country
        .dynamic_modifiers
        .insert("economic".into(), true);
    f.triggers
        .country
        .dynamic_modifiers
        .insert("other".into(), true);
    f.variables.insert("local_stability".into(), 0.1);
    f
}
#[test]
fn exact_registry_subset_and_removal_invalidate_only_dependent_observation() {
    let mut f = country();
    let a = parse("remove_dynamic_modifier={modifier=other}").unwrap();
    assert!(execute(&a, &mut f).complete());
    assert_eq!(f.triggers.country.stability, Some(0.5));
    assert_eq!(
        f.evaluate(&parse("has_dynamic_modifier=other").unwrap()),
        False
    );
    let a = parse("remove_dynamic_modifier={modifier=economic}").unwrap();
    assert!(execute(&a, &mut f).complete());
    assert_eq!(f.triggers.country.stability, None);
    assert_eq!(f.evaluate(&parse("has_stability>0.4").unwrap()), Unknown);
    assert_eq!(
        f.evaluate(&parse("has_dynamic_modifier={modifier=economic}").unwrap()),
        False
    );
    assert_eq!(f.triggers.country.war_support, Some(0.4));
    assert_eq!(f.country_political_power, Some(50.0));
    assert_eq!(f.variables["local_stability"], 0.1);
}
#[test]
fn unknown_or_hooked_registry_selection_and_bad_effect_fail_closed() {
    for (source, selection, reason) in [
        (
            "economic={enable={always=yes} icon=GFX_test stability_factor=0.1 on_remove={unknown=yes}}",
            vec!["economic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "economic={enable={always=no} icon=GFX_test stability_factor=0.1}",
            vec!["economic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "economic={enable={always=yes} icon=GFX_test stability_factor=ROOT.foo}",
            vec!["economic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "economic={enable={always=yes} icon=GFX_test stability_factor=0.1 stability_factor=0.2}",
            vec!["economic"],
            RegistryError::InvalidDefinition,
        ),
        (
            "economic={enable={always=yes} icon=GFX_test stability_factor=0.1} economic={enable={always=yes} icon=GFX_test stability_factor=0.1}",
            vec!["economic"],
            RegistryError::DuplicateDefinition,
        ),
        (
            "outer={economic={enable={always=yes} icon=GFX_test stability_factor=0.1}}",
            vec!["economic"],
            RegistryError::MissingDefinition,
        ),
        (
            "economic={enable={always=yes} icon=GFX_test stability_factor=0.1}",
            vec!["economic", "economic"],
            RegistryError::DuplicateSelection,
        ),
        (
            "ROOT={enable={always=yes} icon=GFX_test stability_factor=0.1}",
            vec!["ROOT"],
            RegistryError::InvalidIdentifier,
        ),
    ] {
        assert_eq!(
            VerifiedRemovableDynamicModifiers::from_direct_definitions(
                &parse(source).unwrap(),
                &selection
            )
            .unwrap_err(),
            reason,
            "{source}"
        );
    }
    for (text, reason) in [
        (
            "remove_dynamic_modifier={modifier=economic scope=AST}",
            HaltReason::InvalidShape,
        ),
        (
            "remove_dynamic_modifier={modifier=economic days=2}",
            HaltReason::InvalidShape,
        ),
        (
            "remove_dynamic_modifier={modifier=economic modifier=other}",
            HaltReason::InvalidShape,
        ),
        (
            "remove_dynamic_modifier={modifier=ROOT}",
            HaltReason::InvalidShape,
        ),
        ("remove_dynamic_modifier=economic", HaltReason::InvalidShape),
        (
            "remove_dynamic_modifier={modifier=ignored}",
            HaltReason::UnsupportedEffect,
        ),
    ] {
        let mut f = country();
        let a = parse(text).unwrap();
        assert_eq!(execute(&a, &mut f).halt.unwrap().reason, reason, "{text}");
        assert_eq!(f.triggers.country.stability, Some(0.5));
        assert!(f.triggers.country.dynamic_modifiers["economic"]);
    }
    for known in [None, Some(false)] {
        let mut f = country();
        if let Some(value) = known {
            f.triggers
                .country
                .dynamic_modifiers
                .insert("economic".into(), value);
        } else {
            f.triggers.country.dynamic_modifiers.remove("economic");
        }
        let a = parse("remove_dynamic_modifier={modifier=economic}").unwrap();
        assert_eq!(
            execute(&a, &mut f).halt.unwrap().reason,
            HaltReason::MissingDynamicModifierObservation
        );
        assert_eq!(
            f.triggers
                .country
                .dynamic_modifiers
                .get("economic")
                .copied(),
            known
        );
        assert_eq!(f.triggers.country.stability, Some(0.5));
    }
    let mut f = country();
    f.triggers.scope = Scope::State;
    let a = parse("remove_dynamic_modifier={modifier=economic}").unwrap();
    assert_eq!(
        execute(&a, &mut f).halt.unwrap().reason,
        HaltReason::WrongOrUnknownScope
    );
}
#[test]
fn batch_late_halt_restores_membership_and_stability() {
    let mut w = RuntimeWorld::default();
    w.countries.insert("AST".into(), country());
    let a = parse("remove_dynamic_modifier={modifier=economic} unsupported=yes").unwrap();
    assert!(
        w.execute_batch(&[RuntimeAction::Country("AST", &a)])
            .is_err()
    );
    assert!(w.countries["AST"].triggers.country.dynamic_modifiers["economic"]);
    assert_eq!(w.countries["AST"].triggers.country.stability, Some(0.5));
}
#[test]
#[ignore = "requires original HOI4_DIR, files read-only"]
fn original_ast_recovery_only_removes_verified_economic_membership() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_DIR").unwrap());
    let c = Catalog::load(&root).unwrap();
    let modifier = "AST_great_depression_taog_spirit";
    let id = "AST_recovery";
    let raw =
        std::fs::read_to_string(root.join("common/dynamic_modifiers/TAOG_dynamic_modifiers.txt"))
            .unwrap();
    let v = VerifiedRemovableDynamicModifiers::from_direct_definitions(
        &parse(&raw).unwrap(),
        &[modifier],
    )
    .unwrap();
    for (verify, presence, reason) in [
        (false, Some(true), Some(HaltReason::UnsupportedEffect)),
        (
            true,
            None,
            Some(HaltReason::MissingDynamicModifierObservation),
        ),
        (true, Some(true), None),
    ] {
        let mut f = country();
        f.triggers
            .country
            .completed_focuses
            .insert(id.into(), false);
        f.triggers
            .country
            .completed_focuses
            .insert("AST_bring_home_the_farmers".into(), true);
        f.triggers
            .country
            .completed_focuses
            .insert("AST_reverse_wage_cuts".into(), true);
        if verify {
            f.verified_removable_dynamic_modifiers = v.clone();
        }
        if let Some(p) = presence {
            f.triggers
                .country
                .dynamic_modifiers
                .insert(modifier.into(), p);
        }
        let mut w = RuntimeWorld::default();
        w.countries.insert("AST".into(), f);
        let result = project_confirmed_world_focus_completion(&c, "AST", id, True, &mut w);
        let f = &w.countries["AST"];
        if let Some(reason) = reason {
            assert!(
                matches!(result,Err(FocusCompletionError::RewardHalt{reason:r,..}) if reason==r),
                "{result:?}"
            );
            assert_eq!(
                f.triggers.country.dynamic_modifiers.get(modifier).copied(),
                presence
            );
            assert_eq!(f.triggers.country.stability, Some(0.5));
            assert!(!f.triggers.country.completed_focuses[id]);
        } else {
            assert_eq!(result.unwrap().applied, 1);
            assert!(!f.triggers.country.dynamic_modifiers[modifier]);
            assert_eq!(f.triggers.country.stability, None);
            assert!(f.triggers.country.completed_focuses[id]);
        }
        assert_eq!(f.triggers.country.war_support, Some(0.4));
        assert_eq!(f.country_political_power, Some(50.0));
    }
}

#[test]
fn verified_removal_cannot_be_shadowed_by_scripted_binding() {
    use hoi4_data_engine::scripted_effects::{
        ExpansionError, ExpansionLimits, ScriptedEffectCatalog,
    };
    let path = std::path::Path::new("common/scripted_effects/fixture.txt");
    let mut c = ScriptedEffectCatalog::default();
    c.add_text(path, "remove_dynamic_modifier={set_country_flag=wrong}")
        .unwrap();
    let ast = parse("remove_dynamic_modifier={modifier=economic}").unwrap();
    assert!(
        matches!(c.expand(&ast,&std::collections::BTreeMap::from([("remove_dynamic_modifier".into(),path.to_owned())]),ExpansionLimits::default()),Err(ExpansionError::ReservedBinding{name}) if name=="remove_dynamic_modifier")
    );
}
