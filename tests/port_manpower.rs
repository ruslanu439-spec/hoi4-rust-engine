use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    script::parse,
    scripted_effects::{ExpansionError, ExpansionLimits, ScriptedEffectCatalog},
    triggers::{
        Scope,
        Truth::{False, True},
    },
};
use std::{collections::BTreeMap, path::Path};

fn observed(scope: Scope, manpower: Option<u64>) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.manpower = manpower;
    f.country_political_power = Some(150.0);
    f
}
#[test]
fn signed_literal_manpower_updates_canonical_trigger_observation() {
    let mut f = observed(Scope::Country, Some(10_000));
    let ast=parse("add_manpower=5000 IF={limit={has_manpower>14999} add_manpower=-5000} ELSE={set_country_flag=wrong} add_manpower=+1 add_manpower=0").unwrap();
    let r = execute(&ast, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!((r.applied, r.selected_branches), (4, 1));
    assert_eq!(f.triggers.country.manpower, Some(10_001));
    assert_eq!(f.evaluate(&parse("has_manpower>10000").unwrap()), True);
    assert_eq!(f.evaluate(&parse("has_manpower<10001").unwrap()), False);
    assert_eq!(f.country_political_power, Some(150.0));
    assert!(f.triggers.country.flags.is_empty());
    assert!(f.variables.is_empty());
}
#[test]
fn integer_boundaries_do_not_round_wrap_or_invent_zero() {
    for (before, delta, expected) in [
        (0, "+9223372036854775807", 9_223_372_036_854_775_807u64),
        (9_223_372_036_854_775_808u64, "-9223372036854775808", 0),
        (u64::MAX - 1, "1", u64::MAX),
        (1, "-1", 0),
    ] {
        let mut f = observed(Scope::Country, Some(before));
        let ast = parse(&format!("add_manpower={delta}")).unwrap();
        assert!(execute(&ast, &mut f).complete(), "{delta}");
        assert_eq!(f.triggers.country.manpower, Some(expected), "{delta}");
    }
}
#[test]
fn missing_scope_dynamic_fractional_and_overflow_fail_before_any_mutation() {
    for (scope, before, source, expected) in [
        (
            Scope::Country,
            None,
            "add_manpower=0",
            HaltReason::MissingManpower,
        ),
        (
            Scope::State,
            Some(100),
            "add_manpower=1",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Unknown,
            Some(100),
            "add_manpower=1",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=100.0",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=var:known",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=known",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=1e3",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=--1",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=9223372036854775808",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=-9223372036854775809",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower={value=1}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower>1",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            Some(100),
            "add_manpower=-101",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            Some(u64::MAX),
            "add_manpower=1",
            HaltReason::UnsupportedNumericValue,
        ),
    ] {
        let mut f = observed(scope, before);
        f.variables.insert("known".into(), 1.0);
        let ast = parse(&format!("{source} set_country_flag=late")).unwrap();
        let r = execute(&ast, &mut f);
        assert_eq!(r.applied, 0, "{source}");
        let halt = r.halt.unwrap();
        assert_eq!(halt.reason, expected, "{source}");
        assert_eq!(halt.path, vec![0], "{source}");
        assert_eq!(f.triggers.country.manpower, before, "{source}");
        assert!(f.triggers.country.flags.is_empty(), "{source}");
        assert_eq!(f.variables["known"], 1.0);
    }
}
#[test]
fn enclosing_world_batch_discards_manpower_and_other_effect_prefixes() {
    let mut w = RuntimeWorld::default();
    w.countries
        .insert("GER".into(), observed(Scope::Country, Some(1_000)));
    let a = parse("add_manpower=500 set_global_flag=prefix").unwrap();
    let b = parse("add_political_power=-75 add_manpower=-5000").unwrap();
    assert!(
        w.execute_batch(&[
            RuntimeAction::Country("GER", &a),
            RuntimeAction::Country("GER", &b)
        ])
        .is_err()
    );
    assert_eq!(w.countries["GER"].triggers.country.manpower, Some(1_000));
    assert_eq!(w.countries["GER"].country_political_power, Some(150.0));
    assert!(w.global_flags.is_empty());
    let b = parse("add_manpower=-500").unwrap();
    let r = w
        .execute_batch(&[
            RuntimeAction::Country("GER", &a),
            RuntimeAction::Country("GER", &b),
        ])
        .unwrap();
    assert_eq!((r[0].applied, r[1].applied), (2, 1));
    assert_eq!(w.countries["GER"].triggers.country.manpower, Some(1_000));
    assert!(w.global_flags["prefix"]);
}
#[test]
fn actual_manpower_primitive_cannot_be_replaced_by_scripted_binding() {
    let mut c = ScriptedEffectCatalog::default();
    let path = Path::new("common/scripted_effects/fixture.txt");
    c.add_text(path, "add_manpower={set_country_flag=wrong}")
        .unwrap();
    let call = parse("add_manpower=yes").unwrap();
    assert!(
        matches!(c.expand(&call,&BTreeMap::from([("add_manpower".into(),path.to_owned())]),ExpansionLimits::default()),
        Err(ExpansionError::ReservedBinding{name}) if name=="add_manpower")
    );
}
