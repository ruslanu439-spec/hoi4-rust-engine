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
    f.triggers.country.tag = Some("AFG".into());
    f.variables.insert("known".into(), 0.2);
    f
}
#[test]
fn exact_short_literal_set_can_initialize_and_overwrite_known_scope() {
    for scope in [Scope::Country, Scope::State] {
        let mut f = country();
        f.triggers.scope = scope;
        let a=parse("set_variable={new=0.1 tooltip=creation_tt} set_variable={tooltip=replace_tt known=-0.1} add_to_variable={new=0.02 tooltip=addition_tt}").unwrap();
        let r = execute(&a, &mut f);
        assert!(r.complete(), "{r:?}");
        assert_eq!(r.applied, 3);
        assert_eq!(f.variables["new"], 0.12);
        assert_eq!(f.variables["known"], -0.1);
        assert_eq!(f.variables.len(), 2);
    }
}
#[test]
fn set_literal_tooltip_is_strict_and_does_not_extend_other_forms() {
    for (source, reason) in [
        (
            "set_variable={known=1 tooltip=tt tooltip=other}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=1 tooltip=tt extra=1}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={var=known tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={value=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=1 var=known tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={ROOT.known=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        ("set_variable={ROOT=1 tooltip=tt}", HaltReason::InvalidShape),
        (
            "set_variable={known=1 tooltip=ROOT}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=1 tooltip=var:tt}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=1 tooltip={key=tt}}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=1 tooltip=tt known=2}",
            HaltReason::InvalidShape,
        ),
        (
            "set_variable={known=known tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "set_variable={known=var:known tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "set_variable={known=0.0001 tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "set_variable={known=1000000 tooltip=tt}",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            "multiply_variable={known=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
        (
            "subtract_from_variable={known=1 tooltip=tt}",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = country();
        let a = parse(source).unwrap();
        let r = execute(&a, &mut f);
        assert_eq!(r.applied, 0, "{source}");
        assert_eq!(r.halt.unwrap().reason, reason, "{source}");
        assert_eq!(f.variables["known"], 0.2);
        assert_eq!(f.variables.len(), 1);
    }
    let mut f = country();
    f.triggers.scope = Scope::Unknown;
    let a = parse("set_variable={new=0.1 tooltip=tt}").unwrap();
    assert_eq!(
        execute(&a, &mut f).halt.unwrap().reason,
        HaltReason::WrongOrUnknownScope
    );
}
#[test]
#[ignore = "requires original HOI4_DIR, files read-only"]
fn original_afg_economic_focus_two_setters_and_one_add_atomic() {
    let root = std::env::var_os("HOI4_DIR").unwrap();
    let c = Catalog::load(std::path::Path::new(&root)).unwrap();
    let id = "AFG_increase_land_and_animal_taxes";
    let gain = "AFG_1923_const_modifier_production_factory_efficiency_gain_factor";
    let max = "AFG_1923_const_modifier_production_factory_max_efficiency_factor";
    let stability = "AFG_1923_const_modifier_stability_factor";
    for (before, reason) in [
        (Some(0.2), None),
        (None, Some(HaltReason::MissingVariableValue)),
        (Some(-999999.999), Some(HaltReason::UnsupportedNumericValue)),
    ] {
        let mut f = country();
        f.triggers
            .country
            .completed_focuses
            .insert(id.into(), false);
        f.triggers
            .country
            .completed_focuses
            .insert("AFG_expand_state_run_factories".into(), true);
        if let Some(v) = before {
            f.variables.insert(stability.into(), v);
        }
        let mut w = RuntimeWorld::default();
        w.countries.insert("AFG".into(), f);
        let result = project_confirmed_world_focus_completion(&c, "AFG", id, True, &mut w);
        let f = &w.countries["AFG"];
        if let Some(expected) = reason {
            assert!(
                matches!(result,Err(FocusCompletionError::RewardHalt{reason,applied_before_halt:2,..}) if reason==expected),
                "{result:?}"
            );
            assert_eq!(f.variables.get(gain), None);
            assert_eq!(f.variables.get(max), None);
            assert_eq!(f.variables.get(stability).copied(), before);
            assert!(!f.triggers.country.completed_focuses[id]);
        } else {
            assert_eq!(result.unwrap().applied, 3);
            assert_eq!(f.variables[gain], 0.1);
            assert_eq!(f.variables[max], 0.1);
            assert_eq!(f.variables[stability], 0.15);
            assert!(f.triggers.country.completed_focuses[id]);
        }
    }
}
