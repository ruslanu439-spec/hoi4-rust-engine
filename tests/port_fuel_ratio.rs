use hoi4_data_engine::{
    effects::{HaltReason, RuntimeFacts, execute},
    runtime::{RuntimeAction, RuntimeWorld},
    script::{Entry, Value, parse},
    triggers::{
        Scope,
        Truth::{False, True, Unknown},
    },
};
fn country(scope: Scope) -> RuntimeFacts {
    let mut f = RuntimeFacts::default();
    f.triggers.scope = scope;
    f.triggers.country.tag = Some("GER".into());
    f.triggers.country.fuel = Some(100.0);
    f.triggers.country.fuel_ratio = Some(0.2);
    f
}
#[test]
fn ratio_assignment_invalidates_unrelated_amount_observation() {
    let mut f = country(Scope::Country);
    let s = parse("set_fuel_ratio=0.8 if={limit={fuel_ratio>0.7} set_country_flag=ok}").unwrap();
    let r = execute(&s, &mut f);
    assert!(r.complete(), "{r:?}");
    assert_eq!(r.applied, 2);
    assert_eq!(f.triggers.country.fuel_ratio, Some(0.8));
    assert_eq!(f.triggers.country.fuel, None);
    assert_eq!(f.evaluate(&parse("fuel_ratio>0.8").unwrap()), False);
    assert_eq!(f.evaluate(&parse("has_fuel>0").unwrap()), Unknown);
    assert!(f.triggers.country.flags["ok"]);
    for n in ["0", "1", "0.125"] {
        f.triggers.country.fuel_ratio = None;
        assert!(execute(&parse(&format!("set_fuel_ratio={n}")).unwrap(), &mut f).complete());
        assert_eq!(f.triggers.country.fuel_ratio, Some(n.parse().unwrap()));
    }
}
#[test]
fn malformed_or_unsupported_ratios_do_not_mutate() {
    for (scope, text, reason) in [
        (
            Scope::State,
            "set_fuel_ratio=0.5",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Unknown,
            "set_fuel_ratio=0.5",
            HaltReason::WrongOrUnknownScope,
        ),
        (
            Scope::Country,
            "set_fuel_ratio=1.01",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_fuel_ratio=-0.1",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_fuel_ratio=0.0001",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_fuel_ratio=var:ratio",
            HaltReason::UnsupportedNumericValue,
        ),
        (
            Scope::Country,
            "set_fuel_ratio={value=0.5}",
            HaltReason::InvalidShape,
        ),
        (
            Scope::Country,
            "set_fuel_ratio>0.5",
            HaltReason::InvalidShape,
        ),
    ] {
        let mut f = country(scope);
        let ast = parse(text).unwrap();
        let r = execute(&ast, &mut f);
        assert_eq!(r.applied, 0);
        assert_eq!(r.halt.unwrap().reason, reason, "{text}");
        assert_eq!(f.triggers.country.fuel, Some(100.0));
        assert_eq!(f.triggers.country.fuel_ratio, Some(0.2));
    }
}
#[test]
fn world_batch_restores_ratio_and_amount_on_halt() {
    let mut w = RuntimeWorld::default();
    w.countries.insert("GER".into(), country(Scope::Country));
    let a = parse("set_fuel_ratio=0.8 set_global_flag=staged").unwrap();
    let b = parse("add_fuel=100").unwrap();
    assert!(
        w.execute_batch(&[
            RuntimeAction::Country("GER", &a),
            RuntimeAction::Country("GER", &b)
        ])
        .is_err()
    );
    assert_eq!(w.countries["GER"].triggers.country.fuel, Some(100.0));
    assert_eq!(w.countries["GER"].triggers.country.fuel_ratio, Some(0.2));
    assert!(w.global_flags.is_empty());
}
#[test]
#[ignore = "requires HOI4_INSTALL, stock data read-only"]
fn original_country_history_literal_ratio_projection() {
    let root = std::path::PathBuf::from(std::env::var_os("HOI4_INSTALL").unwrap());
    let docs =
        std::fs::read_to_string(root.join("documentation/effects_documentation.md")).unwrap();
    assert!(docs.contains("Set country's current fuel ratio relative to its capacity"));
    for (file, tag, expected) in [
        ("GER - Germany.txt", "GER", 0.8),
        ("JAP - Japan.txt", "JAP", 1.0),
    ] {
        let data = std::fs::read_to_string(root.join("history/countries").join(file)).unwrap();
        let ast = parse(&data).unwrap();
        let matching:Vec<_>=ast.iter().filter(|e|matches!(e,Entry::Assign{key,op,value:Value::Atom(_)} if key=="set_fuel_ratio"&&op=="=")).collect();
        assert_eq!(matching.len(), 1);
        let mut f = country(Scope::Country);
        f.triggers.country.tag = Some(tag.into());
        let r = execute(std::slice::from_ref(matching[0]), &mut f);
        assert!(r.complete(), "{r:?}");
        assert_eq!(r.applied, 1);
        assert_eq!(f.triggers.country.fuel_ratio, Some(expected));
        assert_eq!(f.triggers.country.fuel, None);
        assert_eq!(f.evaluate(&parse("fuel_ratio>0.5").unwrap()), True);
    }
}
