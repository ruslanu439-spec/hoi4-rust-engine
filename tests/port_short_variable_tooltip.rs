use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    events::Catalog,
    focus_rules::{FocusCompletionError, project_confirmed_world_focus_completion},
    runtime::RuntimeWorld,
    script::parse,
    triggers::{Scope, Truth::True},
};
fn country() -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = Scope::Country;
    f.triggers.country.tag = Some("PER".into());
    f.variables.insert("x".into(), 0.1);
    f.variables.insert("y".into(), 0.2);
    f
}
#[test]
fn exact_short_literal_add_with_one_tooltip_uses_existing_arithmetic() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = country();
        f.triggers.scope = scope;
        let a=parse("add_to_variable={x=0.02 tooltip=research_tt} add_to_variable={tooltip=stability_tt y=0.01}").unwrap();
        let r = execute(&a, &mut f);
        assert!(r.complete(), "{r:?}");
        assert_eq!((r.applied, r.selected_branches), (2, 0));
        assert_eq!(f.variables["x"], 0.12);
        assert_eq!(f.variables["y"], 0.21);
        assert_eq!(f.variables.len(), 2);
    }
}
#[test]
fn mixed_scoped_dynamic_duplicate_or_other_effect_forms_fail_closed() {
    for (source, reason) in [
        (
            "add_to_variable={x=0.02 tooltip=tt tooltip=other}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 tooltip=tt y=1}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={var=x tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={value=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 var=x tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={ROOT.x=0.02 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 tooltip=ROOT}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 tooltip=var:tt}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 tooltip={localization_key=tt}}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=0.02 tooltip=tt x=0.01}",
            HaltReason::InvalidShape,
        ),
        (
            "add_to_variable={x=y tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "add_to_variable={x=var:y tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "add_to_variable={x=0.0001 tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "add_to_variable={missing=1 tooltip=tt}",
            HaltReason::MissingVariableValue,
        ),
        (
            "subtract_from_variable={x=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        ("set_variable={x=1 tooltip=tt}", HaltReason::InvalidShape),
    ] {
        let mut f = country();
        let a = parse(source).unwrap();
        let r = execute(&a, &mut f);
        assert_eq!(r.applied, 0, "{source}");
        assert_eq!(r.halt.unwrap().reason, reason, "{source}");
        assert_eq!(f.variables["x"], 0.1);
        assert_eq!(f.variables["y"], 0.2);
        assert_eq!(f.variables.len(), 2);
    }
}
#[test]
#[ignore = "requires original HOI4_DIR, files read-only"]
fn original_per_focus_two_literal_additions_and_mark_commit_or_rollback() {
    let root = std::env::var_os("HOI4_DIR").unwrap();
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let id = "PER_his_fathers_footsteps";
    for (before, reason) in [
        (Some(0.2), None),
        (None, Some(HaltReason::MissingVariableValue)),
        (Some(999999.999), Some(HaltReason::UnsupportedNumericValue)),
    ] {
        let mut f = country();
        f.triggers.country.government = Some("neutrality".into());
        f.triggers
            .country
            .completed_focuses
            .insert(id.into(), false);
        f.triggers
            .country
            .completed_focuses
            .insert("PER_assassinate_reza_shah".into(), true);
        f.variables.insert("PER_legacy_research".into(), 0.1);
        if let Some(v) = before {
            f.variables.insert("PER_legacy_stability".into(), v);
        }
        let mut w = RuntimeWorld::default();
        w.countries.insert("PER".into(), f);
        let result = project_confirmed_world_focus_completion(&c, "PER", id, True, &mut w);
        let f = &w.countries["PER"];
        if let Some(expected) = reason {
            assert!(
                matches!(result,Err(FocusCompletionError::RewardHalt{reason,applied_before_halt:1,..}) if reason==expected),
                "{result:?}"
            );
            assert_eq!(f.variables["PER_legacy_research"], 0.1);
            assert_eq!(f.variables.get("PER_legacy_stability").copied(), before);
            assert!(!f.triggers.country.completed_focuses[id]);
        } else {
            assert_eq!(result.unwrap().applied, 2);
            assert_eq!(f.variables["PER_legacy_research"], 0.12);
            assert_eq!(f.variables["PER_legacy_stability"], 0.21);
            assert!(f.triggers.country.completed_focuses[id]);
        }
    }
}
